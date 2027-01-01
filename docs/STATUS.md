# Status and handoff (2027-01-01)

Where the project stands against its goal, what is still wrong, and how to go on. The plan itself is
[ROADMAP.md](../ROADMAP.md). The goal check that led to this state is
[the audit of 2026-12-31](AUDIT-2026-12-31.md); the earlier one is [here](AUDIT-2026-12-30.md).

**The goal is not met, and no build should be released.** The work from here is Phases 10-15.

## State by goal

| Goal | State | Evidence |
|---|---|---|
| Real files survive | Good | 148/148 WP 6-8 files are byte-identical after an unedited save |
| WP accepts our files | Good on the fixtures | Live WP 8.1 opens, edits and saves 33 of 33 files (14 fixtures, the same 14 after an edit here, 5 generated): `scripts/gate_phase10_live.py`. It shows no `[Unknown]` code in 27 documents, one per feature family: `scripts/gate_phase11_unknown.py` |
| Same text as WP | Nearly | 281/285 old files (WP 4.2/5.x), 49/49 WP 6-8 files, 99/99 shipped templates |
| Same page counts | Partly | 239/283 old, 46/49 WP 6-8, 97/99 shipped (99 when Corel's fonts are visible) |
| Same line ends | Partly | 95.7% of 133,383 old, 97.5% of 20,307 WP 6-8 (98.8% with Corel's fonts), 294 of 406 shipped |
| Pixel-exact canvas | Not met | 66.0% of WP's ink pixels coincide on the 14 fixtures (73.4% with `WORDEXACT_RASTERIZER=wp`). WP's own rasterizer is now in `crates/wp-render/src/t1`: 2800 of 2820 base glyphs equal WP's, all from 25 px per em up. It is off by default until the small sizes are exact |
| PDF parity | Partly | WP 8.1 for Linux has no PDF export; its PostScript is the reference and can now be produced without a window (`scripts/wp_print_reference.py`). Page counts are compared for all files, page contents only in samples |
| All features | Not met | 216 menu commands: 112 working, 36 shallow, 68 missing ([note 30](re/30-menu-inventory.md)). All 28 shipped macros parse; 7 play with known commands only |
| Speed and memory | Partly | At 0.10 CPU and 24 MiB: faster than WP or equal in typing, Page Up and Down, a held Down arrow, Reveal Codes, and saving up to 40 pages. Slower: Ctrl+End after an edit at 40 and 200 pages, the scroll arrow, saving 200 pages. See [note 28](re/28-performance.md) |
| 7 Linux and Windows targets | Good | Tests pass on all 7, and the digests of their output are equal. This compares wordexact with itself, not with WP. See "Last CI run" below |
| macOS | Waiting | GitHub's hosted runners; opt-in in CI |

"Same" figures are for a build as users get it: the free fonts in the repository, the widths measured
from live WP for 14 of its faces and its printer faces, and none of Corel's files. Page counts accept
either the count of WP's window or that of WP's print (they differ in a few files).

## Last CI run

[Run 53071691347](https://github.com/skgsara/wordexact/actions/runs/53071691347) (`fcd51d2`, the merged
state described here): all 9 jobs green on the 7 targets, and the digests of their output are equal.
The canvas digests differ from earlier runs on purpose (letters are now placed by WP's rule for a run
of text). The run before it failed on the three 32-bit targets in one memory test whose limit assumed
64-bit tokens; that is repaired. CI builds debug only and runs no test that drives the window.

## What changed on 2027-01-01

Five pieces of work, each checked by a second, independent review against live WP 8.1. The reviews
repaired six faults and confirmed the rest.

- **Data safety.** Attribute pairs inside styles (0 failures in 20,000 random sessions without paste).
  Files that are not documents are refused instead of imported as text. Note numbers are written as
  WP writes them. Code `0x88` is identified. Unknown macro commands are reported. `wp-cli convert`
  rejects unknown formats. Floating cells that refer to a table cell calculate in WP.
- **Layout.** Back Tab after text, double indent, WP's two fixed-pitch printer faces, line ends inside
  merge commands, widths of 14 of WP's faces measured from the live program.
- **Canvas.** WP's rasterizer in integers, WP's rule for placing a run of letters, one-pixel underline
  rows. WP's own print works again (one patched byte in a private copy of `xwppmgr`; [note 09](re/09-postscript-pdf-export.md)).
- **Speed.** A typed character on page 1 no longer discards the pages behind it. The caret is read
  from the lines of its page. A scroll moves rows. Cut and Paste of 200 pages take 36 and 38 MiB
  (67 and 88 before).
- **Window.** WP's menus in its order, WP 8.1 for Linux's own keys (about 90 pressed in the live
  program), blank first document, check marks, 16 commands added, WP's own codes for File Name, Line
  Height, Force Page, Word/Letter Spacing and Paragraph Format.

## Known defects

Data and compatibility:
- After Backspace or Delete joins two styled paragraphs, a later paste can leave an Off code without
  On (1 to 2 in 4,000 to 8,000 random sessions with paste).
- A Bold Off/On pair inside a heading is drawn plain here and bold by WP. WP itself changes the
  automatic style instead of writing codes (`D4 54`, packet `0x7B`); that is not built.
- wordexact reads, hides and steps over `0x88` but does not write it; WP writes it after centred or
  flush-right text. `0x8C` is not identified.
- Files saved by an older wordexact get note digits only when a note is added or removed.
- 4 of 285 old files (WP 4.2/5.x) differ from WP in their text.
- Merge: 5 commands are refused with a warning and 17 are skipped with a warning; none of the 17 was
  compared with a live merge.
- Macros: cursor commands clear the block, so `SelectMode (On!)` selects nothing. 17 of the 28
  shipped macros name commands wordexact does not know (most are dialog commands).
- Raw codes still shown: 6,674 in the 49 WP 6-8 files and 1,280 in the 99 shipped files.
- The comparison of old files depends on the date: 8 files hold a date code and WP's side was
  recorded in December 2026.

Layout:
- Text beside a box uses one side only; WP fills every room from the left (16 of 88 files with boxes).
- A table beside a paragraph box is drawn over the box; WP moves the first row's text down.
- Center tabs with text beyond the right margin, the grid of dot leaders.
- A footer with paired font size codes around a file name code is 25 WPU higher in WP (file `44de`,
  9 pages here, 10 in WP).
- A header holding a vertical graphics line and stored line ends is 7 lines high in WP and as high
  as the line here (file `d822`).
- Fixed-pitch printer faces: the sizes at which WP switches face depend on the font descriptor;
  Large and Fine on these faces use other faces in WP.
- Lines below 2.6 pt are too high. Imported equations are 5 to 15% too high.
- Footnotes of parallel columns carried to an empty page stand 13 pt too low.

Canvas:
- The new rasterizer differs from WP in 20 of 1,410 base glyphs at 12 to 16 px per em, which is the
  size of 12 pt text on screen. The clean-up rules of [note 29](re/29-glyph-rasterizer.md) section 9.7 are the open part.
- Not yet WP's: the baseline row, the cut at the line bottom, zoom steps, the strikeout row, table
  rules. The caret and spelling marks can sit one pixel beside the letters.
- Synthetic italic and bold, accented letters built from two glyphs, and 27 faces are unverified.

Speed and memory (0.10 CPU, 24 MiB, container's count):
- Slower than WP: Ctrl+End after an edit at 40 and 200 pages (every page is laid out again at about
  0.55 ms each; WP needs about 0.14), the scroll arrow (the whole pane is sent to the X server), and
  saving 200 pages.
- Resident memory is 22 to 35 MiB against WP's 9 to 11. Cut or Paste of 200 pages peaks at 36 to 38 MiB.

Window:
- 68 menu commands are missing and 36 shallow. The Font, Print and Open dialogs are not WP's.
- Tiled windows show text only in the active one. Some mnemonic letters in submenus go to the parent menu.
- Paste Special > Unformatted keeps its setting if no paste follows. Force Page > None does nothing.

## Next steps

1. Phase 13: make the small sizes of the rasterizer exact, then switch it on; commit WP-made bitmaps
   of the free fonts as test data (approved). Then the screen rules still open.
2. Phase 12: a per-paragraph cache of line ends (WP keeps soft returns in the document), an X-side
   copy for scrolling, a cheaper save.
3. Phase 11: the raw codes seen most often; write `0x88`; WP's automatic style update.
4. Phase 14: the commands prepared by [note 32](re/32-format-menu-codes.md) (line numbering, overstrike,
   paragraph border), Show ¶, an Other Codes dialog, then dialogs.
5. Phase 10 and 11 gates: both scripts pass on this machine and CI is green. Open before ticking Phase 11: the script looks at the main text only, not inside notes, headers and boxes.
6. Phase 15.

## Decisions

Settled by the owner:
- Widths measured from WP's output may be included; widths from Corel's or Bitstream's metrics files may not (2026-12-31).
- Bitmaps that WP makes from the free bundled fonts may be committed as test data; nothing made from Corel's fonts (2027-01-01).
- "486/Pentium-class" is an emulated limit: 0.10 of a modern processor. The 32-bit build stays `i686` with SSE2 (2027-01-01).
- The 24 MiB limit is the container's count, as on a machine of 1999 that could drop program pages. Resident memory is still reported (2027-01-01).

Open:
- For the fixed-pitch printer faces wordexact follows WP's window (Courier in 10 and 12 pt only), not
  WP's print, which scales them. Three files therefore have the window's page counts. Keep that?
- The widths of 14 display faces were measured from live WP by the approved method. Confirm that this extension is wanted.
- How much slower than WP may a step be before the Phase 12 gate fails? Runs at 0.10 CPU differ by about 100 ms.
- WP leaves boxes with OLE objects empty; wordexact draws their pictures. Keep that?
- Some files of `corpus-v1` are IMO circulars, not public domain as labelled. Postponed by the owner; to be settled before a release.

## How to check

A fresh machine has no reference files. Set them up first ([reference/NOTES.md](../reference/NOTES.md)):

```bash
./scripts/setup_reference.sh
python3 scripts/fetch_wpd_corpus.py --from-release
cargo build --workspace && cargo build --workspace --release
```

| Check | Command | Needs |
|---|---|---|
| Unit and integration tests | `cargo test --workspace` | nothing |
| Offline suites | each of `scripts/diff_phase{4_replay,5_multipage,5_m2,5_m3,5_m4,9_m1,9_m2,9_m3,9_m4}.py --wp-cli-only` (debug build) | nothing |
| Unedited save | `python3 scripts/test_lossless_roundtrip.py` | corpus |
| Comparison with WP | `python3 scripts/compare_real_files.py oracle`, then `printed`, then `compare` | corpus, Docker, WP |
| WP accepts our files | `python3 scripts/gate_phase10_live.py`, `python3 scripts/gate_phase11_unknown.py` | Docker, WP |
| WP's own print | `python3 scripts/wp_print_reference.py setup` once, then `print` | Docker, WP |
| Letters against WP's | `python3 scripts/glyph_reference.py collect`, then `compare` | Docker, WP |
| Line positions in WP | `python3 scripts/wp_line_probe.py`, `python3 scripts/measure_wp_widths.py` | Docker, WP |
| Window | `scripts/test_{phase3_gui,phase6_gui,phase7_mdi,safe_saving,phase14_gui}_xvfb.py` | Xvfb |
| Speed | `python3 scripts/bench_vs_xwp.py --trials 3 --cpu 0.10 --mem 24 --gate` | Docker, WP, `no-pango` build |
| Random edits | tests `paged_layout`, `paint_fuzz`, `attr_fuzz` with the settings in notes [28](re/28-performance.md) and [18](re/18-native-outline-encoding.md) | nothing |

The `oracle` step takes hours; its results are kept in `reference/`, which is not in git. To see
what users get, run `compare` from a directory outside the repository with
`WORDEXACT_METRICS=/nonexistent`, so that Corel's fonts are not found. `diff_phase2_visual.py` has no
offline mode. In the window, exit is Shift+Ctrl+F4; Ctrl+Q is Find QuickMark, as in WP.
