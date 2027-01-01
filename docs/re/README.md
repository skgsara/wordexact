# Reverse Engineering Notes (`docs/re/`)

Clean-room documentation index for binary triage, symbol maps, file format notes, and behavioral quirks verified against the live WP 8.1 reference binary.

> **Hard Rule:** Store extracted binaries, ISOs, `.deb` packages, proprietary fonts, and Ghidra project databases (`*.rep`, `*.gpr`) strictly inside `/reference/` (gitignored). Commit only clean-room notes here.

> **Read this first.** "Completed" in the headings below means built and tested inside wordexact on
> the day the note was written. It does not mean equal to WP 8.1: see [the status page](../STATUS.md)
> and the two audits ([2026-12-30](../AUDIT-2026-12-30.md), [2026-12-31](../AUDIT-2026-12-31.md)).
> Notes 04 to 17 are kept as history. Their test counts, sizes, `f1_1px` scores and digest counts are
> out of date; an `f1_1px` of 0.93 to 0.99 corresponds to 55 to 82% of ink pixels being equal. Notes
> 18 onward describe WP's own behaviour and are the ones to rely on.

## Completed (Phase 0)
- [00-triage.md](00-triage.md) — Binary triage of `xwp` (7.8 MB ELF32 i386, `libc5`, statically linked X11/Motif), companion `wpbin/`/`shbin10/` tools, SCCS source idents, `.wpd` prefix header table, font/driver inventory, and verified Docker `--tmpfs` + host `Xvfb` oracle setup.
- [01-symbols.md](01-symbols.md) — Headless Ghidra 12.1.4 symbol map of `xwp` (25,887 functions, 23 entry points, 209 `<EXTERNAL>` imported symbols, memory blocks, domain keyword groups, and top 50 largest functions).

## Completed (Phase 1)
- [02-wpd-format.md](02-wpd-format.md) — `.wpd` prefix header (`index_area_ptr = 0x0200`), extended header `file_size`, 14-byte index table, document-area token stream codec, and live WP 8.1 Gate A–D round-trip verification.
- [03-corpus-testing.md](03-corpus-testing.md) — Real-world WP `<= 8.1` corpus pipeline, empirical `0x5E` Prefix TimeStamp version filter, stress-test results, and pinned [`corpus-v1`](https://github.com/skgsara/wordexact/releases/tag/corpus-v1) GitHub Release.

## Completed (Phase 2)
- [04-font-metrics-layout.md](04-font-metrics-layout.md) — Corel Type 1 font metrics, deterministic FreeType monochrome rasterization flags, WPU line-breaking/layout math, Reveal Codes split-pane visual spec, and live WP 8.1 Phase 2 Gate visual diff results.

## Completed (Phase 3 — Linux & Windows; macOS CI deferred)
- [05-hybrid-gui-shell.md](05-hybrid-gui-shell.md) — Hybrid `fltk-rs` Motif desktop shell, `DocumentCanvas` `fl_draw_image()` RGBA8 blit invariants, keyboard/mouse/selection/Reveal Codes interactivity, live `Xvfb` verification (`0` diff pixels), and verified Linux ↔ Windows CI bit-exact canvas parity (macOS CI opt-in pending GitHub runner availability).

## Completed (Phase 4)
- [06-differential-testing.md](06-differential-testing.md) — Expanded `wp-cli` JSON command protocol, canonical `.wpd` differ (`diff-wpd`), pure-Rust integer-centipt PostScript/PDF 1.4 exporters, empirically verified WP 8.1 quirks (`0xF1` undo polarity, `0x84` typed hyphen, `0xD0 0x09` Hard Page, `0xE0 0x30` QuickIndent + ~1-space tab clearance, regular-width bold spaces), and 6/6 passing live WP 8.1 replay results.

## Completed (Phase 5 — Milestone 1)
- [07-multipage-headers-pagenum.md](07-multipage-headers-pagenum.md) — Multi-page pagination, headers/footers (`0xD6`/`0x08`), inline display numbers (`0xDA`), page numbering/suppression (`0xD1`/`0xD8`/`0xD9`/`0x62`), shared outer edge row between headers/footers and page numbers, WP 8.1 lazy total-pages quirk, `9 px` stacked inter-page gap, multi-page PS/PDF 1.4 export, and 7/7 live probe + 5/5 visual probe + cross-open verification.

## Completed (Phase 5 — Milestone 2)
- [08-tables-columns-styles.md](08-tables-columns-styles.md) — Tables (`0xD4 0x2A/2C/2B`, `0xD0 0x0A/0B/11`, `0x42`, merged-cell `0x85` spans), columns (`0xD2 0x02` Newspaper/Balanced/Parallel, `[SCol]` soft-space quirk), styles (`0x30`, `0xDD 0x00..=0x0B`, empirically verified `0xDD 0x02` `tail = 0xFF` fix), conditional PS `/TF` vs PDF `re f` `0`-px Ghostscript parity, 7/7 live + 6/6 visual probes (`f1_1px = 0.9038–0.9917`), live cross-open verification, and 49/49 filtered corpus layout+PDF stress test.

## Completed (Phase 5 — Milestone 3)
- [09-postscript-pdf-export.md](09-postscript-pdf-export.md) — Native WP 8.1 print pipeline triage (`xwppmgr` SIGSEGV), `0xD4 0x1A` face-only + required `0xD4 0x1B` font-size quirk, DSC 3.0 PS & PDF 1.4 export engine (Type 1 `.pfb`/`.afm` embedding, EOF padding truncation, 27-slot CP1252 WinAnsi + `ISOLatin1Encoding` `39`/`45`/`96` parity, arbitrary RGB, stretched-space underlines, merged `/TF` fills, per-page orientation/`setpagedevice`, `/PageLabels`, deterministic `/Info`, chunked `/ToUnicode`), `0`-px Ghostscript 100/300 DPI parity across Corel/Charter/CI fonts, live WP 8.1 cross-open & `f1_1px`, and 49/49 filtered corpus embedded-font export stress test (`1310` pages).

## Completed (Phase 5 — Milestone 4)
- [10-macros-and-preferences.md](10-macros-and-preferences.md) — `.wcm` container & in-place `xwp -macro` auto-compilation (`0x0A`/`0x13`/`0x15` stripping), live-verified PerfectScript quirks (plural `Italics!`, `AttributeRelativeSizeToggle`/`AttributePositionToggle`, `Tab ()` → `[Hd Left Ind]` on centered lines, shipped `transpos.wcm`/`capital.wcm`), 10-category Preferences hub & deterministic `LF`-only INI codec, `0x12` Extended Document Summary schema (`520 B` fixed `0x0011` slot + `SummaryDate`), 9/9 live WP 8.1 cross-play & cross-open checks, and verified Linux ↔ Windows CI parity (`58/58 [MATCH]`, run [`52656902708`](https://github.com/skgsara/wordexact/actions/runs/52656902708)).

## Completed (Phase 6)
- [11-motif-gui-and-icons.md](11-motif-gui-and-icons.md) — Authentic WP 8.1 Motif desktop shell inside `wp-gui` (40 clean-room 16-color VGA/Motif icons + etched disabled variants, 22-icon Toolbar with pale-yellow QuickTips, context-sensitive Property Bar, toggleable `Alt+Shift+F3` / `--ruler` Ruler Bar with `150 WPU` snapping and draggable margins, scrollbar `@-38|>`/`@-32|>` page-jump buttons, interactive 4-well Application Bar, static Document/Reveal Codes QuickMenus, and illustrated 10-icon Preferences Hub), 5/5 live `Xvfb` checks passing (`0` diff blit px), and zero diffs in `wp-core`/`wp-render`.

## Completed (Phase 7)
- [12-performance-mdi-benchmark.md](12-performance-mdi-benchmark.md) — Gap buffer, bounded delta undo log (`5,056×` smaller on 20-page doc), lazy AFM header indexing (`10.15 ms`, `0 → 3` AFMs on Corel 504-AFM corpus), `IncrementalLayoutCache` (`15.3×–44.4×` speedup rebuilding `1` page), 1-bit packed glyph LRU (`3,891 B` for 90 glyphs), persistent `PixelBuffer` + caret-only dirty-rect repaint + `doc_id` guard, Motif MDI tabs & cascaded child windows (`test_phase7_mdi_xvfb.py` 5/5 debug & release), and stripped LTO release binaries. Its layout cache and its benchmark are replaced by [note 28](28-performance.md).

## Completed (Phase 8 — 7/9 Platforms Verified Live; 2 macOS Opt-In)
- [13-cross-platform-parity-matrix.md](13-cross-platform-parity-matrix.md) — Pure-integer `wp-render` (`ScaleRatio`, `reveal_codes_ratio_bps`, `reveal_chip_tip_inset`, 0 floats), statically bundled FreeType `2.13.2` (`freetype-sys-nopng 0.24.0`, `ft_ffi.rs`, Linux `hide_ft.map` symbol isolation with `global:` before `local:` for GNU `ld` 2.40), 32-bit overflow audit (incl. streaming SHA-256 & `isize::try_from`), optional Linux `no-pango` FLTK build + `BLIT_STRIP_ROWS = 32` strip-blitting, and live 7-platform GitHub Actions CI parity (`52684111180`, `0a2dca9`, **58/58 `[MATCH]`** across Linux `x86_64`/`aarch64`/`i686`/`armv7` & Windows `x86_64`/`i686`/`aarch64`; 2 macOS targets opt-in via `include_macos=true`).

## Completed (Phase 9 — Milestone 1)
- [14-typography-layout-charsets.md](14-typography-layout-charsets.md) — M2/M3 layout delta fixes (`0xD3 0x05` mid-line flush `f1_1px=0.8863`, fixed-pitch `0 WPU` auto-leading + truncating `size_50pt / 3` `f1_1px=0.8765`), custom tab stops & dot leaders (`0xD3 0x04`, `0xE0`, `0xD4 0x00`/`0x1E`, inline `TabTarget` same-line `CenterOnMargins`+`FlushRight`, shared `compute_tab_widths_override`/`effective_line_end_sub`), `DoubleIndent` line-1 right margin & Back Tab, hyphenation (`0xD3 0x02/03/06`, `0x82/84/86/90`), Keep Together / Center Page / Advance (6 modes) / Delay Codes (`0xD1 0x15` + `0x08`), authentic WP 8.1 Character Sets `0..=14` (verified Set 3/6/7/8 indices incl. `WP 6 Full 1 238 1` PFB slot `c+1` offset), zero-float procedural fallbacks, Box Drawing vector + conditional Base-14 `Symbol`/`/WESymbolToUnicode` export, Draft & Two-Page Views, `91/91` debug/release tests, **64/64 `[MATCH]`** determinism digests, live WP 8.1 parity, and 49/49 `--embed-fonts` corpus PDFs (`1,331` pages).

## Completed (Phase 9 — Milestone 2)
- [15-longdoc-legal-academic.md](15-longdoc-legal-academic.md) — Footnotes & Endnotes (`0xD7 0x00..=0x03`, `0xDA 0x0E..=0x11`, `0xD3 0x14/15`), Watermarks A/B (`0xD6 0x04/05`, `0xD4 0x19` 25% shading, `SUPPRESS_WATERMARK_A = 0x40`), Comments (`0xD4 0x1D` → `0x1B` → `0x08`, `#FFFFC8` bubble, excluded from `pdftotext`), Bookmarks & QuickMark (`0xD4 0x25` → `0x09`), Hyperlinks (`0xDB 0x40/41`, button bevel, PDF `/Annots` `/URI`/`/Dest`), Outlines/Bullets/Counters (`0xDC 0x50..=0x55`, remapped off WP 6–8 `0xDC 0x11` collision), Generated Lists TOC/Index (`2-4`)/TOA (`passim`)/Cross-References (`0xDB 0x50..=0x69`), Master/Subdocuments (`0xDB 0x70..=0x72`, PID remap & cycle guard), Document Compare (`[Redln]`/`[Stkout]`, Accept/Reject), **95/95** debug/release tests, **70/70 `[MATCH]`** determinism digests (`65/65` unchanged vs M1 baseline), live WP 8.1 cross-open (`p1_ink_px=4500`), 7-page `[0,0,0,0,0,0,0]` GS parity, all 5 `Xvfb` GUI suites, and 49/49 `--embed-fonts` corpus PDFs (`1,415` pages).

## Completed (Phase 9 — Milestone 3)
- [16-graphics-equations-table-pro.md](16-graphics-equations-table-pro.md) — Graphics Boxes (`0xDB 0x80`, anchors, authentic WP `SquareLeft`/`SquareRight` wrap, borders, fills, captions), 7 pure-Rust codecs (PNG, BMP, JPEG, TIFF, EPS, WPG 1.0/2.0), clean-room Vector Draw & Chart tool (`WEV1` in `0x6F`), WP Equation Editor (pure-integer 2D math layout), Table Pro & spreadsheet formula engine (`0xDB 0x82..=0x84`, `Tab`/`Shift+Tab`/`Ctrl+Tab`, repeating header rows, ref shifting, `#CYCLE!`, numeric `IF`/`PMT`/`SUM`/`AVE`) + Floating Cells (`0xDB 0x85/86`), soft-wrap exclusion & box-collision + `restore_table_cursor` fixes, Windows `pdftotext -enc UTF-8` CI fix, **105/105** debug/release tests, **0** floats in `wp-render`, 3-page `[0, 0, 0]` GS parity, all 6 `Xvfb` GUI suites, **49/49** `--embed-fonts` corpus PDFs (`1,416` pages), **183/183** real corpus `0x6F` WPG 2.0 packets decoded cleanly (`0` panics), and live GitHub Actions CI run [`52765625235`](https://github.com/skgsara/wordexact/actions/runs/52765625235) (`5bb5f54`): **76/76 `[MATCH]`** across all 7 Linux & Windows runners (`71/71` unchanged vs M2 CI baseline `52755813661`).

## Completed (Phase 9 — Milestone 4)
- [17-proofing-merge-converters-printing.md](17-proofing-merge-converters-printing.md) — Clean-room Spell-As-You-Go & Spell Checker (built-in English lexicon + morphology + Hunspell `.dic`/`.aff`, pure-integer wavy red squiggle `[220,20,20,255]`, `spell_dict_rev` invalidation), QuickCorrect (as-you-type + batch), Thesaurus (+ custom `.ths` & recursive drill-down dialog), Mail Merge (`0xDB 0x90..=0x9B`, `.wpd`/table/delimited, `IF`/`IFBLANK`/`IFNOTBLANK`/`ELSE`/`ENDIF`/`NEXTRECORD`/`DATE`, `--fixed-date`, blank-line removal), #10–DL Envelopes (pure-integer USPS POSTNET WPG 2.0 barcode), Avery 5160–5167 Labels, Multi-Key Sort, Converters (OLE2 CFBF v3/v4, WP 4.2/5.0/5.1, bidirectional RTF 1.5/HTML5/Plain Text UTF-8/UTF-16/CP1252, XOR-encrypted `.wpd`), Native OS Printing (CUPS `lp`/`lpr`/`lpstat`, Win32/PowerShell raw spooling, `--dry-run`, `--spool-file`), full M1–M4 PerfectScript macro coverage, `wp-cli` 8 MiB main-thread stack fix (`fc23cd3`), **120/120** debug/release tests (0 warnings), **0** floats in `wp-render`, `no-pango` (`5.8 MiB`, `FT_SYMBOLS=0`, `25` libs), **9/9** offline diff suites (`[0]` GS on M4 envelope, `[0,0,0]` on M3), **7/7** `Xvfb` GUI suites, `335`-file `test_wpd_corpus.py`, **284/286** legacy corpus conversions (`wp50` 10/10, `wp51` 272/272, `wp42_and_mac` 2/4, `0` panics), and live GitHub Actions CI run [`52778553250`](https://github.com/skgsara/wordexact/actions/runs/52778553250) (`fc23cd3`): **82/82 `[MATCH]`** across all 7 Linux & Windows runners (`76/76` unchanged vs M3 CI baseline `52765625235`; macOS opt-in via `include_macos=true`).

## Completed (Native outline encoding)
- [18-native-outline-encoding.md](18-native-outline-encoding.md) — WP 8.1's own codes for outlines, bullets, counters, note references and footnote options, and conversion of old wordexact files that made WP hang or drop text.

## Completed (Phase 10 safety fixes)
- [19-table-pagination.md](19-table-pagination.md) — Tables, tall rows and columns continuing across pages, and the off-page text warning.
- [20-safe-saving.md](20-safe-saving.md) — Atomic saving, save prompt, timed and original backups, format question and macro file errors.

## Phase 11 foundation (native file compatibility)
- [21-lossless-round-trip.md](21-lossless-round-trip.md) — How every byte of a WP file survives open and save, what a new document contains, and rules for adding typed codes.
- [22-real-file-comparison.md](22-real-file-comparison.md) — Automated comparison with live WP 8.1 over the three real-file sets, the WP 4.2/5.x conversion tables and raw-code names.
- [23-native-graphics.md](23-native-graphics.md) — WP 8.1's own codes for graphics boxes and lines, their styles, content, captions and borders, WPG 2 pictures, the WP 5.x import, and conversion of old wordexact files.
- [24-native-merge.md](24-native-merge.md) — WP 8.1's own merge codes and what each command does in a merge, automatic dates and their formats, labels, subdivided pages and lines between columns.
- [25-native-tables.md](25-native-tables.md) — WP 8.1's own codes for tables, rows, cells and floating cells, how WP draws and changes tables, calculation, and conversion of old wordexact files.
- [26-native-refs.md](26-native-refs.md) — WP 8.1's own codes for links, marks, lists, indexes, tables of authorities, cross-references and subdocuments, what Generate writes, and conversion of old wordexact files.

## Phase 13 (canvas and print fidelity)
- [27-line-breaking.md](27-line-breaking.md) — How WP 8.1 fills lines and pages: widths, justified lines, tabs and indents, line heights, page ends, notes, styles, the choice of font, and the metrics table.

- [29-glyph-rasterizer.md](29-glyph-rasterizer.md) — How WP 8.1 turns Type 1 outlines into pixels and places them on the screen, the figures of the implementation against WP's bitmaps, and how WP prints the bundled free fonts for the committed test data.

## Phase 12 (speed and memory)
- [28-performance.md](28-performance.md) — Page-by-page layout, line ends kept between layouts, scrolling inside the X server, tokens in four bytes, drawing once per frame, the random tests that compare with work done from scratch, and the measured comparison with WP 8.1.

## Phase 14 (features and interface)
- [30-menu-inventory.md](30-menu-inventory.md) — Every command in the menus of live WP 8.1 with its key, mapped to working, shallow or missing in wordexact, and the keys pressed in the live program.
- [31-filename-code.md](31-filename-code.md) — The file name code of Insert > Other > Filename, read from files made in live WP 8.1 and checked in both directions.
- [32-format-menu-codes.md](32-format-menu-codes.md) — Line Height, Force Page, Word/Letter Spacing and Paragraph Format as WP 8.1 writes them, and the bytes of Overstrike and Line Numbering.
- [33-editing-parts.md](33-editing-parts.md) — How WP 8.1 edits headers, footers, watermarks, notes and comments (on the page or in a window of its own), its dialogs for them, and wordexact's editing windows.
- [34-wp-dialogs.md](34-wp-dialogs.md) — WP 8.1's Font, Print, Open and Save As dialogs as captured, control by control, and what each control does in wordexact's rebuilt dialogs.
- [35-help.md](35-help.md) — What each command of WP 8.1's Help menu does, every page of PerfectExpert, and wordexact's own help pages, search and panel.
- [37-format-commands.md](37-format-commands.md) — Line numbering, drop caps, page and paragraph borders and fills, hidden text, typesetting, redline method, two-sided printing, note options and the view switches: WP 8.1's codes, its layout rules, and what is left.
- [38-graphics.md](38-graphics.md) — Shapes, line and dash strokes, boxes in a line of text, graphics styles, equations with the formula WP keeps, charts and drawings of WP Draw, bar codes: WP 8.1's bytes, its rules for the screen and the print, and what is left.
- [40-tools-menu.md](40-tools-menu.md) — The Tools menu: the bars and dialogs of Reference, outlines, merge, our grammar checker and its false alarms, language and character mapping, our address book, and the macro language with the shipped macros.
- [41-file-menu.md](41-file-menu.md) — The File menu: converters for Word, RTF, HTML, WordPerfect 4.2 to 5.1 and text, ExpressDocs, Version Control and its file format, linked spreadsheets and their codes, mail, remote files, the file dialog.

## Phase 15 (packaging)
- [36-packaging.md](36-packaging.md) — How releases are built and packaged, which systems they run on and how that is checked, and what CI does in real windows.
