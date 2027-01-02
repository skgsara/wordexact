# WordPerfect 8.1 for Linux — Rust Rewrite Roadmap

## Architectural Rules
- **Core Parity:** `.wpd` binary output, Reveal Codes stream, pagination, and PostScript/PDF export MUST be bit-for-bit/layout-identical across macOS, Windows, and Linux.
- **UI Strategy:** Hybrid — `fltk-rs` for Motif-style window chrome/dialogs; custom pure-Rust pixel buffer (`wp-render`) for the document view and Reveal Codes pane.
- **Verification:** Every feature milestone must be verified against the real WP 8.1 binary running in `Xvfb` (via `xwp8users.com` compatibility setup) or via Ghidra decompilation notes in `docs/re/`.
- **Supported Platform Targets:**
  - **macOS:** `x86_64`, `arm64` *(CI opt-in until GitHub restores hosted macOS runner capacity)*
  - **Linux:** `x86` (`i686`), `x86_64`, `arm` (`armv7`), `arm64` (`aarch64`)
  - **Windows:** `x86` (`i686`), `x86_64`, `arm64` (`aarch64`)
- **Long-Term Performance & Memory Benchmark:** Under the hardware performance/memory envelope of WordPerfect 8.1 for Linux's minimum requirements (486/Pentium-class CPU cap, 16–24 MB RAM budget), `wordexact` must match or exceed original 32-bit `xwp` speed and stay within budget across startup, open, sustained typing, scrolling, Reveal Codes toggle, and PS/PDF export.

> **Status correction (2026-12-30).** An audit against the live WP 8.1 binary ([docs/AUDIT-2026-12-30.md](docs/AUDIT-2026-12-30.md)) found that several items below were marked complete without meeting the parity goal. `[~]` means: built and tested inside wordexact, but **not** compatible with, or not matching, real WP 8.1. The remaining work is Phases 10-15. No release may claim "full WP 8.1 parity" before Phase 15's gate passes.

**Definition of done from here on:** a feature is `[x]` only when (1) WP 8.1 recognises wordexact's file natively, (2) wordexact reads and displays WP's own files containing it, and (3) the live check is recorded in `docs/re/`. A match with wordexact's own output on other platforms is not evidence of parity.

---

## Phase 0: Reference Lab & Binary Triage
- [x] Run `scripts/setup_reference.sh` to extract `wp-full_8.1-12_i386.deb` and `fonts-*` into `reference/`.
- [x] Run triage (`file`, `ldd`, `nm`, `strings`) on `xwp` and its shared libraries; log findings in `docs/re/00-triage.md`.
- [x] Verify the real WP 8.1 binary launches in headless `Xvfb` and can open/save a `.wpd` file.
- [x] Set up headless Ghidra (`analyzeHeadless`) to generate an initial function/symbol map in `docs/re/01-symbols.md`.

## Phase 1: Minimal `.wpd` & Reveal Codes Engine (`wp-core`)
- [x] Implement `.wpd` prefix header, document area, and index packet parser/writer (cross-referencing `libwpd` and Ghidra).
- [x] Model WordPerfect's linear streaming token buffer (characters + paired/unpaired Reveal Codes: `[Bold On]`, `[Bold Off]`, `[HRt]`, `[SRt]`, `[Tab]`, `[Margin]`).
- [x] Implement cursor navigation and basic text insertion/deletion over the token stream.
- [x] **Gate:** Round-trip test — open a real WP 8.1 `.wpd` file in `wp-cli`, save it back out, and verify the real WP 8.1 opens it cleanly.

## Phase 2: Font Metrics & Pixel-Exact Canvas (`wp-render`)
- [~] Load extracted Corel Type 1 fonts (`.pfb`/`.afm`) in `wp-render` using FreeType with fixed hinting/rasterization settings across all OSes. **Correction: WP uses its own Type 1 rasterizer; exact ink match is 50.7%. See Phase 13.**
- [x] Reverse-engineer WP 8.1's line-breaking, word-wrap, and WPU (WordPerfect Units, 1200 units/inch) coordinate math.
- [x] Render a single-page document and the bottom **Reveal Codes** split pane to an in-memory RGBA buffer (`PNG` exportable via `wp-cli`).
- [x] **Gate:** Visual diff of a 1-page formatted document rendered by `wp-cli` vs. a screenshot of real WP 8.1 in `Xvfb`.

## Phase 3: Hybrid FLTK Desktop Shell (`wp-gui`)
- [x] Build the main `fltk-rs` window with classic 1990s Motif-style bevels, menu bar (`File`, `Edit`, `View`, `Insert`, `Format`, `Tools`, `Window`, `Help`), and status bar.
- [x] Embed a custom FLTK widget that blits `wp-render`'s RGBA framebuffer via `fl_draw_image()`.
- [x] Wire keyboard events, blinking cursor, mouse selection, and `Alt+F3` (toggle Reveal Codes).
- [x] **Gate:** Compile and run natively on Linux, macOS, and Windows with identical document canvas rendering. *(Linux & Windows CI bit-exact parity verified across all 5 cases; macOS CI opt-in via `workflow_dispatch` until GitHub resolves the Dec 2026 hosted macOS runner outage.)*

## Phase 4: Automated Differential Testing (`wp-cli`)
- [x] Build a JSON command interface in `wp-cli` (open, type, apply format code, save `.wpd`, dump PNG, export PS/PDF).
- [x] Write a test runner script that replays identical keystroke sequences in both real WP 8.1 (`Xvfb` + `xdotool`) and `wp-cli`, then compares `.wpd` bytes and rendered pixels.

## Phase 5: Feature Parity Expansion (Iterative)
- [x] Multi-page pagination, headers/footers, and page numbering.
- [~] Tables, columns, and styles. **Correction: native line styles, fills, alignment and some column types are not read. See Phase 11.**
- [~] PostScript / PDF export engine matching WP 8.1's exact page layout. **Correction: never compared with WP's own print; page counts differ in 19/92 templates. See Phases 10 and 13.**
- [~] Macro engine & remaining preference dialogs. **Correction: 15 of 28 shipped US macros do not parse, and unknown commands are skipped silently. See Phase 14.**

## Phase 6: Authentic WP 8.1 FLTK GUI & Clean-Room Motif Icon Set (`wp-gui`)
- [x] Add cohesive clean-room 16-color Motif pixel-art icons (`crates/wp-gui/src/icons.rs`: 30× `16×16` toolbar/property-bar icons + 10× `24×24` Preferences Hub icons + classic etched disabled variants).
- [x] Implement two-tier **Toolbar** (icon buttons, Motif dividers, pale-yellow QuickTips) and context-sensitive **Property Bar** (Font Face, Font Size, B/I/U, Justification, Line Spacing, QuickStyle, Zoom, Font dialog).
- [x] Implement toggleable **Ruler Bar** (`View -> Ruler Bar` / `Alt+Shift+F3` / `--ruler`) aligned to paper geometry with inch/metric ticks, default tab markers, and draggable Left/Right margin triangles.
- [x] Add vertical scrollbar **Page Up / Page Down** jump buttons, interactive clickable 4-well **Application Bar** (honoring `Preferences::app_bar`), **QuickMenus** (right-click context menus on Document & Reveal Codes panes), and illustrated 10-icon **Preferences Hub**.
- [x] **Gate:** Pass `cargo test --workspace`, updated `scripts/test_phase3_gui_xvfb.py`, new `scripts/test_phase6_gui_xvfb.py` (including visual inspection), and preserve all 58/58 offline CI bit-exact parity digests.

## Phase 7: Core Performance Architecture, MDI & Head-to-Head Benchmark vs `xwp`
- [x] Replace `Vec<Token>` edits with a **gap buffer** for `O(1)` typing locality and replace whole-document undo snapshots with a compact **delta undo log**.
- [x] Cache `DocumentLayout` incrementally, reuse a persistent `PixelBuffer` with dirty-rect repaint (decoupling cursor blink to a tiny caret rect), add lazy AFM indexing and a bounded 1-bit packed glyph LRU cache.
- [x] Implement **MDI multi-document tabs/windows** (`Window -> Cascade`, multiple open `.wpd` buffers) on top of the low-memory architecture.
- [~] Tune `[profile.release]` (`lto`, `codegen-units = 1`, `strip`) and build an automated speed + Peak RSS benchmark harness comparing `wordexact` directly against live 32-bit `xwp` under identical constrained CPU/RAM caps. **Correction: the benchmark timed its own sleeps on a 3-page file; typing and long documents miss the target. See Phase 12.**

## Phase 8: 9-Platform Build & Bit-Exact Parity Matrix
- [x] Convert remaining `f32` rounding in `wp-render` (`renderer.rs`, `buffer.rs`) to pure integer arithmetic to eliminate x87/FMA drift across `i686`/`armv7`/`aarch64`/`x86_64`.
- [x] Pin/vendor a single FreeType version across all platforms and complete a 32-bit overflow audit (`checked_mul` / `try_from`).
- [x] Enable optional Linux `no-pango` FLTK build and expand CI matrix to Linux (`i686`, `x86_64`, `armv7`, `aarch64`) and Windows (`i686`, `x86_64`, `aarch64`), with macOS (`x86_64`, `arm64`) ready to enable once GitHub restores hosted macOS runners.

## Phase 9: Complete WordPerfect 8.1 Feature Parity (Iterative Milestones M1–M4)
- [x] **M1 (Typography & Layout Completeness):** Fixed known M2/M3 layout deltas (`0xD3 0x05` mid-line flush → `f1_1px=0.8863`; fixed-pitch `0 WPU` auto-leading + truncating `size_50pt / 3` → `f1_1px=0.8765`, up from `0.7100`), custom tab stops & dot leaders (`0xD3 0x04`, `0xE0`, `0xD4 0x00`/`0x1E`, inline `TabTarget` same-line `CenterOnMargins`+`FlushRight`, multi-tab `Decimal`/`Right`/`Center` wrap math), Left/Hanging/Double indents (line-1 right margin) & Back Tab, hyphenation (`0xD3 0x02/03/06`, `0x82/84/86/90`, clean-room H-Zone engine), Keep Together / Widow-Orphan / Center Page, Advance (6 modes), Delay Codes (`0xD1 0x15` + `0x08`), Draft & Two-Page Views, all 15 WP Character Sets (`Ctrl+W`, verified Set 3/6/7/8 indices, zero-float procedural fallbacks, Box Drawing vector + conditional Base-14 `Symbol`/`/ToUnicode` export). Verified **91/91** debug & release tests (0 warnings), **64/64 `[MATCH]`** determinism digests, live WP 8.1 cross-open & M2/M3 oracles, GUI `Xvfb` suites, `no-pango` (`FT_SYMBOLS=0`), and 49/49 `--embed-fonts` corpus PDFs (`1,331` pages). *(See [`docs/re/14-typography-layout-charsets.md`](docs/re/14-typography-layout-charsets.md).)*
- [~] **M2 (Long-Document & Legal/Academic Tools):** Footnotes & Endnotes (`0xD7 0x00..=0x03`, `0xDA 0x0E..=0x11`, Endnote Placement `0xD3 0x14/15`), Watermarks A/B (`0xD6 0x04/05`, `0xD4 0x19` 25% shading, `SUPPRESS_WATERMARK_A = 0x40`), Comments (`0xD4 0x1D` → `0x1B` → `0x08`, `#FFFFC8` bubble, excluded from `pdftotext`), Bookmarks & QuickMark (`0xD4 0x25` → `0x09`), Hyperlinks (`0xDB 0x40/41`, button bevel, PDF `/Annots` `/URI`/`/Dest`), Outlines / Bullets & Numbering / Counters (`0xDC 0x50..=0x55`, remapped off WP 6–8 `0xDC 0x11` collision), Generated Lists (TOC, Index w/ `2-4` collapsing, TOA w/ `passim`, Cross-References, idempotent fixed-point `generate_document`), Master/Subdocuments (PID remap & cycle guard), and Document Compare (LCS/Myers Word/Phrase/Sentence/Paragraph, `[Redln]`/`[Stkout]`, Accept/Reject). Verified **95/95** debug & release tests (0 warnings), **0** floats in `wp-render`, **70/70 `[MATCH]`** determinism digests (`65/65` unchanged vs M1 baseline), live WP 8.1 cross-open (`p1_ink_px=4500`), 7-page `[0,0,0,0,0,0,0]` GS parity, all 5 `Xvfb` GUI suites, `no-pango` (`FT_COUNT=0`), and 49/49 `--embed-fonts` corpus PDFs (`1,415` pages). *(See [`docs/re/15-longdoc-legal-academic.md`](docs/re/15-longdoc-legal-academic.md).)* **Correction: outline, counter, link, list, cross-reference and subdocument codes are not WP's. See Phase 11.**
- [~] **M3 (Graphics Boxes, Images, Full Tables & Equations):** Graphics Boxes (`0xDB 0x80`, anchors, authentic WP `SquareLeft`/`SquareRight` wrap, borders, shading, captions), 7 pure-Rust codecs (PNG, BMP, JPEG, TIFF, EPS, WPG 1.0/2.0) & PS/PDF `/XObject /Image` embedding, clean-room Vector Draw & Chart tool (`WEV1` in `0x6F`), WP Equation Editor (pure-integer 2D math layout), Table Pro (`0xDB 0x82..=0x84`, `Tab`/`Shift+Tab`/`Ctrl+Tab`, row/col insert/delete w/ ref shifting, repeating header rows, custom borders/shading, spreadsheet formulas w/ `#CYCLE!` detection) & inline Floating Cells (`0xDB 0x85/86`), plus Windows `pdftotext -enc UTF-8` CI fix. Verified **105/105** debug & release tests (0 warnings), **0** floats in `wp-render`, `no-pango` (`FT_COUNT=0`, `25` libs), 3-page `[0, 0, 0]` GS parity, all 8 offline diff scripts, all 6 `Xvfb` GUI suites, **49/49** `--embed-fonts` corpus PDFs (`1,416` pages), **183/183** real corpus `0x6F` WPG 2.0 packets decoded cleanly (`0` panics), and live GitHub Actions CI run [`52765625235`](https://github.com/skgsara/wordexact/actions/runs/52765625235) (`5bb5f54`): **76/76 `[MATCH]`** across all 7 Linux & Windows runners (`71/71` unchanged vs M2 CI baseline `52755813661`). *(See [`docs/re/16-graphics-equations-table-pro.md`](docs/re/16-graphics-equations-table-pro.md).)* **Correction: graphics, equation and formula codes are not WP's; never checked live. See Phase 11.**
- [~] **M4 (Proofing, Mail Merge, Converters & Native Printing):** Clean-room Spell-As-You-Go & Spell Checker (English lexicon + morphology + Hunspell `.dic`/`.aff`, pure-integer wavy red squiggle `[220,20,20,255]`, `spell_dict_rev` invalidation), QuickCorrect (as-you-type + batch), Thesaurus (+ custom `.ths`, recursive drill-down UI), Mail Merge (`0xDB 0x90..=0x9B`, `.wpd`/table/delimited, `IF`/`IFBLANK`/`IFNOTBLANK`/`ELSE`/`ENDIF`/`NEXTRECORD`/`DATE`, `--fixed-date`, blank-line removal), #10–DL Envelopes (pure-integer USPS POSTNET WPG 2.0 barcode), Avery 5160–5167 Labels, Multi-Key Sort, Converters (OLE2 CFBF v3/v4, WP 4.2/5.0/5.1, bidirectional RTF 1.5/HTML5/Plain Text UTF-8/UTF-16/CP1252, XOR-encrypted `.wpd`), Native OS Printing (CUPS `lp`/`lpr`/`lpstat`, Win32/PowerShell raw spooling, `--dry-run`, `--spool-file`), full M1–M4 PerfectScript macro coverage, and `wp-cli` 8 MiB main-thread stack fix (`fc23cd3`). Verified **120/120** debug & release tests (0 warnings), **0** floats in `wp-render`, `no-pango` (`5.8 MiB`, `FT_SYMBOLS=0`, `25` libs), **9/9** offline diff suites (`[0]` GS on M4 envelope, `[0,0,0]` on M3), **7/7** `Xvfb` GUI suites, `335`-file `test_wpd_corpus.py`, **284/286** legacy corpus conversions (`wp50` 10/10, `wp51` 272/272, `wp42_and_mac` 2/4, `0` panics), and live GitHub Actions CI run [`52778553250`](https://github.com/skgsara/wordexact/actions/runs/52778553250) (`fc23cd3`): **82/82 `[MATCH]`** across all 7 Linux & Windows runners (`76/76` unchanged vs M3 CI baseline `52765625235`; macOS opt-in via `include_macos=true`). *(See [`docs/re/17-proofing-merge-converters-printing.md`](docs/re/17-proofing-merge-converters-printing.md).)* **Correction: merge codes are not WP's. See Phases 10, 11 and 14.**

## Phase 10: Data Safety (before any build is given to users)
State of 2027-01-01: the repairs of 2026-12-31 were rechecked against live WP 8.1 and hold ([docs/AUDIT-2026-12-31.md](docs/AUDIT-2026-12-31.md)); the defects that check found were repaired and reviewed independently. See [docs/STATUS.md](docs/STATUS.md).
- [x] Bullets, outline items and counters written by wordexact never hang WP 8.1 or lose text there; note references show the right number. *33 of 33 files pass `scripts/gate_phase10_live.py`; note digits are written as WP writes them.*
- [~] Tables break across pages, so canvas, PostScript and PDF never drop text off the page; exports warn if anything is off-page.
- [x] Atomic saves, working Timed/Original backups with crash recovery, Save as the default answer when closing, a format prompt before replacing legacy files, and reported macro file errors.
- [~] Readable text on machines without Type 1 fonts (bundled, freely licensed fallback fonts).
- [~] Spell checker with a proper, freely licensed word list and an auto-fix that never changes correct words. *In 38,800 words of real text it changed 8, one of them a correct product name.*
- [~] Malformed images cannot crash the program or exhaust memory. *20,923 damaged pictures were handled. Pictures of 16000 x 16000 no longer exhaust 1 GiB. Files that are not documents (pictures, archives, programs) are refused.*
- [x] `LICENSE-MIT`, `LICENSE-APACHE` and `THIRD_PARTY_NOTICES.md`.
- [~] Review `corpus-v1`: 5 files are International Maritime Organization circulars, not US-government works as labelled. *The copyright is stated in [note 03](docs/re/03-corpus-testing.md), section 6, and in the texts of later corpus releases (owner, 2027-01-01). Open: the text of the published release.*
- [x] Attribute pairs stay paired under any edit. *0 failures in 20,000 random sessions with paste for each of four seeds, since joined paragraphs keep one style.*
- [x] **Gate:** live WP 8.1 opens, edits and saves every fixture without a hang or lost text; full CI green. *`scripts/gate_phase10_live.py`: 33 of 33 on 2027-01-01; CI run [53071691347](https://github.com/skgsara/wordexact/actions/runs/53071691347) green on all 7 targets. The owner's corpus review above stays open for a release.*

## Phase 11: Native File Compatibility
Each item means reading **and** writing WP's own encoding, and converting files that contain the old invented codes. Test inputs, always opened in live WP 8.1 for comparison:

| Set | Files | Use |
|---|---:|---|
| `corpus-v1` WP 6-8 (`wp60`, `wp61_81_bare`) | 49 | Real users' documents: codes, layout, page counts, round trip |
| `corpus-v1` WP 4.2/5.x and Mac (`wp42_and_mac`, `wp50`, `wp51`) | 286 | Import: compare our conversion with WP 8.1 opening the same file |
| Corel's shipped US templates and samples (gitignored `reference/`) | 99 | Forms, graphics, merge, tables; never committed |

Fetch the corpus with `python3 scripts/fetch_wpd_corpus.py --from-release`. No code of these files is shown raw any more (2027-01-01, third round).
- [x] Automated comparison over all three sets, reporting per file: text equal, page count equal, unknown codes, missing graphics (`scripts/compare_real_files.py`, [docs/re/22](docs/re/22-real-file-comparison.md)). Text equals WP's in 49/49 corpus WP 6-8 files, 99/99 shipped files and 281/285 legacy files; page counts in 48/49, 99/99 and 264/283 with what a build contains (WP's print or window count; `compare_real_files.py printed` records the print count).
- [~] WP 4.2/5.x import matches WP 8.1. All 286 files now import; 97.4% of formatting codes equal those of WP's own converter (30.5% before). Open: WP 4.2 fonts and notes, equation heights.
- [~] Graphics boxes and lines (`0xDF`), including images, text boxes, charts and equations ([docs/re/23](docs/re/23-native-graphics.md)). None is missing in the real files any more. Open: Windows metafiles, gradient fills, chart label sizes, bold vector text, equation size.
- [~] Merge commands (`0xDE`, [docs/re/24](docs/re/24-native-merge.md)). `form.ltr` with `address` gives 8 records with WP's text. 15 of the skipped commands were compared with a live merge and are equal. Open: STEPON does not stop for a key; two REPEATROW forms with fields behind the command.
- [~] Table line styles, fills, alignment, cell attributes, fixed row heights and native formulas ([docs/re/25](docs/re/25-native-tables.md)). Open: some decimal and all-justified cells, rotated cells, non-dollar currencies.
- [~] Hyperlinks, contents/index/authorities lists, cross-references, subdocuments and floating cells ([docs/re/26](docs/re/26-native-refs.md)).
- [~] Automatic dates, labels, subdivided pages, remaining column types, curly quotes and named-font matching. Open: `.lab` files, column frames, unused labels in page numbers.
- [x] Lossless round trip: 148/148 real files byte-identical after an unedited save, and an inserted word changes only itself and the file size field ([docs/re/21](docs/re/21-lossless-round-trip.md), `scripts/test_lossless_roundtrip.py`).
- [x] **Gate:** 148/148 real files byte-identical after an unedited round trip; WP 8.1 shows no `[Unknown]` code in any wordexact file. *2027-01-01, merged fourth round: 148/148; 57 of 57 documents of `scripts/gate_phase11_unknown.py`, one per feature family, and the 54 headers, notes, captions, equations, boxes and Delay codes opened in them: no `[Unknown]`, no lost code or packet. The open points in the items above are features and layout, not this gate.*

## Phase 12: Performance Envelope
- [x] Replace the benchmark: measure until the work is finished, include X server CPU, use 2-, 40- and 200-page documents and one with tables and notes (`scripts/bench_vs_xwp.py`, [docs/re/28](docs/re/28-performance.md)).
- [x] Cut the cost per typed character: 600 characters take 26-34 ms of CPU from 2 to 200 pages (WP 45-56 ms).
- [~] Bound layout memory by keeping only nearby pages laid out in detail. A 200-page document edits under 24 MiB. Cut and Paste of 200 pages peak at 36 and 38 MiB without a limit (67 and 88 before). A token in a document now takes 4 bytes. Peak RSS is 22 to 28 MiB, 2.4 to 2.6 times WP's; the container's count is 8 to 15 MiB.
- [x] Page Up and Down, a held Down arrow, Reveal Codes and saving up to 40 pages are no slower than WP.
- [x] Ctrl+End after an edit (line ends of plain paragraphs are kept between layouts), the scroll arrow (an X-side copy through FLTK's `fl_scroll`) and saving 200 pages are no slower than WP.
- [x] Owner decision (2027-01-01): "486/Pentium-class" is an emulated limit (0.10 of a modern processor); the 32-bit build stays `i686` with SSE2. The 24 MiB limit is the container's count.
- [ ] **Gate:** a 40-page document opens, edits and saves under 0.10 CPU / 24 MiB, no slower than WP 8.1 in any measured operation. *`bench_vs_xwp.py --trials 3 --cpu 0.10 --mem 24 --gate` exits 0 at 2, 40 and 200 pages in three runs by three parties on 2027-01-01. Not ticked: typing 600 characters failed the gate in earlier runs of that day when the X server was slow, and the gate was not run after the third round. It now allows 10% or 100 ms, whichever is more.*

## Phase 13: Canvas and Print Fidelity
- [x] Reproduce WP 8.1's own glyph rasterizer (FreeType's output does not match at any setting tried). *Implemented in integers in `crates/wp-render/src/t1` from [docs/re/29](docs/re/29-glyph-rasterizer.md) and the default since 2027-01-01: 2820 of 2820 base glyphs equal WP's, 78,335 of 78,388 over 285 faces (the rest are glyphs a face lacks), and 7,896 of 7,896 bitmaps WP made from the bundled free fonts, committed as test data. Open: LanguageGroup 1, synthetic italic above 366 px per em, bold smear on the screen, 11 faces WP would not print.*
- [~] Fix line breaks, column positions, page counts, Outline/Shadow text and the Reveal Codes pane layout. *Line breaks and page counts: rules and figures in [`docs/re/27-line-breaking.md`](docs/re/27-line-breaking.md). The measured widths of WP's six printer faces are built in (approved by the owner on 2026-12-31); widths from Corel's metrics files stay out. Widths of 14 more WP faces were measured from the live program. WP's rule for placing a run of letters and its underline rows are in use. Baseline row, cut at the line bottom, zoom steps and table rules are WP's at 100% (151 of 152 fixture lines in WP's row; 71.2% of WP's ink coincides, 76.6% with Corel's fonts). Open: the baseline row at other zooms, the strikeout row, the left margin column, widths of bold and italic faces, Outline/Shadow text, the Reveal Codes pane.*
- [~] Use WP's native PostScript as the print reference. *WP prints without a window again (`scripts/wp_print_reference.py`, [docs/re/09](docs/re/09-postscript-pdf-export.md)); page counts of all real files are compared. Page contents: `scripts/compare_print.py`; 78.0% of WP's lines in the WP 6-8 files and 80.4% in the shipped ones have the same baseline.* WP 8.1 for Linux has no PDF export, so the PDF goal becomes "PDF pages equal WP's PostScript pages".
- [x] Replace the `f1_1px >= 0.70` gates with exact-pixel, line-break and page-count checks. *`scripts/gate_phase13_canvas.py`: no tolerance, recorded floors that only rise, for the fixtures and 15 real files.*
- [ ] **Gate:** exact canvas match on the fixtures; correct page counts for all 92 US templates.

## Phase 14: Missing Features and Interface
- [~] The missing and shallow of 216 menu commands ([docs/re/30](docs/re/30-menu-inventory.md)). *210 work, 5 are shallow (Grammatik, Grammar-As-You-Go, Word/Letter Spacing, PerfectExpert, Remote Window), and Novell GroupWise is left out: it is grey in WP too.*
- [x] Editing existing graphics boxes, headers, footers, notes and watermarks from the GUI. *Headers, footers, notes, captions and text boxes are edited on the page, as in WP ([docs/re/39](docs/re/39-editing-selections.md)); boxes, shapes, equations, charts and drawings with WP's commands ([docs/re/38](docs/re/38-graphics.md)).*
- [~] WP's default shortcuts, toolbar order, dialog controls and file dialog; correct menu check marks and Window list; blank first document. *Done: the keys of WP 8.1 for Linux (exceptions in [docs/re/11](docs/re/11-motif-gui-and-icons.md)), bar order, check marks, Window list, blank first document. WP's Font, Print, Open and Save As dialogs are rebuilt and compared; Output Options is there. Open: Booklet Printing, Font Map, Print Quality and Color, some toolbar buttons.*
- [~] Macro language coverage: all shipped macros run, and unknown commands are reported. *Dialogs, search options, notes, headers, styles, table cells, borders, Undo and many more are built ([docs/re/40](docs/re/40-tools-menu.md)). 11 of 28 shipped macros give WP's codes in the parts compared. Open: the other 17, DateText and DateValue, recording of boxes.*
- [x] Remaining file converters, including MS Word. *Reads `.doc`, `.docx`, RTF, HTML, WordStar and WP 4.2 to 5.1; writes `.docx`, RTF, HTML, WP 5.1, 5.0, 4.2 and text ([docs/re/41](docs/re/41-file-menu.md), which also says what is left out and why).*
- [ ] **Gate:** every native menu command is mapped to a working equivalent, with a live comparison capture.

## Phase 15: Packaging and Release
- [x] Release workflow building optimized binaries for the 7 Linux/Windows targets on a baseline old enough for current stable distributions (`.github/workflows/release.yml`; the Linux programs need glibc 2.30).
- [x] Installers/packages, icon, desktop entry, file association, no console window on Windows, bundled crate licence texts, user documentation ([docs/re/36](docs/re/36-packaging.md), [docs/user](docs/user)).
- [x] Interactive GUI tests on Windows and Linux in CI.
- [ ] macOS (`x86_64`, `arm64`) once hosted runners return.
- [~] **Gate:** clean-machine install test on each target. *Passed on the 7 Linux and Windows targets (release run [53147270000](https://github.com/skgsara/wordexact/actions/runs/53147270000), 2027-01-01). Open: macOS.* An **alpha** may be published after Phase 10 plus this packaging work if its notes list the open phases.
