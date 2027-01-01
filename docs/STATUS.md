# Status and handoff (2027-01-01, after the second round)

Where the project stands against its goal, what is still wrong, and how to go on. The plan itself is
[ROADMAP.md](../ROADMAP.md). The goal check that led to this state is
[the audit of 2026-12-31](AUDIT-2026-12-31.md); the earlier one is [here](AUDIT-2026-12-30.md).

**The goal is not met, and no build should be released.** The work from here is Phases 11-15.

## State by goal

| Goal | State | Evidence |
|---|---|---|
| Real files survive | Good | 148/148 WP 6-8 files are byte-identical after an unedited save |
| WP accepts our files | Good on the fixtures | Live WP 8.1 opens, edits and saves 33 of 33 files: `scripts/gate_phase10_live.py`. It shows no `[Unknown]` code in 27 documents, one per feature family, nor in the 6 headers, notes and boxes the script opens: `scripts/gate_phase11_unknown.py` |
| Same text as WP | Nearly | 281/285 old files (WP 4.2/5.x), 49/49 WP 6-8 files, 99/99 shipped templates |
| Same page counts | Partly | 239/283 old, 47/49 WP 6-8, 97/99 shipped (99 when Corel's fonts are visible) |
| Same line ends | Partly | 95.7% of 133,383 old, 97.5% of 20,307 WP 6-8 (98.8% with Corel's fonts), 294 of 406 shipped |
| Codes shown raw | Nearly | 11 in the 49 WP 6-8 files and 12 in the 99 shipped files (6,674 and 1,280 before) |
| Pixel-exact canvas | Not met | WP's own rasterizer is now the default and equals WP in every compared glyph (see below). On the 14 fixtures 71.2% of WP's ink pixels coincide with a build as users get it, 76.6% with Corel's fonts; 151 of 152 text lines stand in WP's row. What is left is horizontal: widths, justified spaces, bold and italic faces |
| PDF parity | Partly | WP 8.1 for Linux has no PDF export; its PostScript is the reference (`scripts/wp_print_reference.py`). Page counts are compared for all files, page contents only in samples |
| All features | Not met | 216 menu commands: 123 working, 34 shallow, 59 missing ([note 30](re/30-menu-inventory.md)). All 28 shipped macros parse; most still name commands wordexact does not know |
| Speed and memory | Good on this machine | At 0.10 CPU and 24 MiB no measured step is slower than WP at 2, 40 and 200 pages (`bench_vs_xwp.py --gate` exits 0). Typing 600 characters is not reliably inside the gate: the X server is sometimes slow for both programs. Resident memory is 22 to 28 MiB against WP's 9 to 11; the container's count is 8 to 15 MiB against 5 to 8 |
| 7 Linux and Windows targets | Good | See "Last CI run" below |
| macOS | Waiting | GitHub's hosted runners; opt-in in CI |

"Same" figures are for a build as users get it: the free fonts in the repository, the widths measured
from live WP for 14 of its faces and its printer faces, and none of Corel's files. Page counts accept
either the count of WP's window or that of WP's print (they differ in a few files).

Rasterizer figures: 2820 of 2820 base glyphs (3290 of 3290 with 35 px), 78,335 of 78,388 over 285
faces (the 53 left are glyphs a face lacks or code 39 in four symbol faces), and 7,896 of 7,896
bitmaps WP made from the 12 bundled TeX Gyre faces, which are committed and compared in `cargo test`.
A reviewer printed 13,536 more at sizes not in the file; all equal.

## Last CI run

[Run 53099667647](https://github.com/skgsara/wordexact/actions/runs/53099667647) (`03a37f8`, the merged
state described here): all 9 jobs green on the 7 targets, and the 82 digests of their output are
equal. This compares wordexact with itself, not with WP. The digests differ from earlier runs on
purpose (WP's rasterizer is the default now). The Windows jobs linked FLTK's `fl_scroll` for the
first time. The run before it failed on the three Windows targets in one new test that took `/etc/x`
for a full path; that is repaired. CI builds debug only and runs no test that drives the window.

## What changed in the second round (2027-01-01)

Five pieces of work, each checked by a second, independent review against live WP 8.1 with cases of
its own. The reviews repaired nine faults and confirmed the rest. All five are merged.

- **Rasterizer.** The fill stage was rewritten from WP's rules ([note 29](re/29-glyph-rasterizer.md) section 10); every compared
  glyph is now equal, and it is the default (`WORDEXACT_RASTERIZER=freetype` brings FreeType back;
  FreeType still draws other formats, missing glyphs and sizes from 400 px per em). WP prints the
  bundled free fonts (how: [reference/NOTES.md](../reference/NOTES.md)); those bitmaps are test data. Synthetic italic,
  FamilyBlues, accented letters, flex and triple stems are verified. Screen rules: baseline row, cut
  at the line bottom, first line of a table cell, zoom steps, caret and spelling marks.
- **Speed.** Line ends of plain paragraphs are kept between layouts. Frames are paced by the time the
  thread ran. A scroll is an X-side copy (`fl_scroll`). Saving runs only the passes a document needs.
  A token in a document takes 4 bytes instead of 16 (`TokenBuffer`).
- **Native codes.** The frequent raw codes are named or hidden as WP does. `0x88` is written after
  centred and flush-right text. Joined paragraphs keep one style (0 failures in 20,000 random
  sessions with paste, four seeds). Styles are refreshed as WP does on opening. The Phase 11 gate
  opens headers, notes and boxes. Macro select mode and cursor commands; 15 merge commands compared
  with a live merge; a fixed date for the legacy comparison.
- **Layout.** Text beside a box fills every room from the left; tables beside a box; the dot leader
  grid; right and decimal tabs with text too wide; files `44de` and `d822`; paired size codes do not
  nest; overstrike; lines below 2.6 pt.
- **Window.** Show ¶ with WP's own marks; editing windows for headers, footers, watermarks, notes and
  comments; Paragraph Border/Fill, Make It Fit, Other Codes (Ctrl+F6), Undelete; WP's Font, Print,
  Open and Save As dialogs; tiled windows show their text.

The first round of the same day is described in [the audit's follow-up](AUDIT-2026-12-31.md).

## Known defects

Data and compatibility:
- A WP-made file with a heading whose codes WP has not yet rewritten loses one `D4 0A` code
  (13 bytes) on a plain open and save. The 148-file check does not catch it.
- `0x88`: a file saved straight after a letter typed into aligned text has no mark in WP and one
  here. Not covered: pasted or replaced text and decimal tabs. `Tab` behind flush-right text writes
  a tab here and nothing in WP.
- WP's automatic style update is read and refreshed but not written in WP's form (`D4 54`); the
  Off/On pair wordexact writes is kept and drawn the same by WP.
- With Reveal Codes closed, WP's cursor passes codes; wordexact always behaves as WP with the pane open.
- Newly named codes have no layout effect yet: underline of spaces and tabs, kerning, thousands
  separator, centre on position. Raw still: `00`, `B9`, `E1 00/01`, one form of `D2 00`, `D3 17`.
- The plain Tab key writes a tab behind text where WP writes an indent.
- 4 of 285 old files differ from WP in their text (in two, WP drops a character the source has).
- Merge: STEPON, and REPEATROW outside a table or in two rows of one form.
- Macros: `Type ()` writes `-` as a plain character where WP writes its hyphen code; `StyleOn` is
  unknown; dialog, search-option, border, table-cell and note-edit commands are not built.
- The Phase 11 gate does not open captions, equation boxes or the codes held by a Delay code.

Layout:
- `PagedLayout` gives one page more than the full layout for corpus file `fb5f0ed416f1_421232.wp`
  after a hard page break near token 19356 (`PAGED_FIRST_SEED=32 PAGED_ROUNDS=50`, round 39). Older
  than this round.
- Several boxes in one paragraph that push each other: WP places a box at 348 WPU from the paper
  edge where wordexact stops at the left margin.
- Inside table cells, headers and notes words are not cut at the end of a narrow room beside a box.
- Center tab text running beyond the right margin (measured in [note 27](re/27-line-breaking.md), not built).
- A footer with an 18 pt code before Flush Right is about 24 WPU higher in WP.
- Legacy page counts stay at 239/283: 13 of the 44 differing files appear to be miscounts on WP's
  recorded side, about 28 are real (list in [note 22](re/22-real-file-comparison.md)).
- Line numbering (`D3 12`) is not laid out. Overstrike is not laid out in cells, headers and notes.
- Fixed-pitch printer faces: Large and Fine, and the size edges by font descriptor.
- Imported equations are 5 to 15% too high. Footnotes of parallel columns carried to an empty page
  stand 13 pt too low.

Canvas:
- At zooms other than 100% the baseline row can be one row off (150%: one lower; 75%: one higher).
  No formula fits all measured cases ([note 29](re/29-glyph-rasterizer.md) section 9.11).
- Synthetic italic differs from WP above about 366 px per em. Fonts with LanguageGroup 1 differ
  (none is bundled or installed). Bold smear on the screen is not wired in.
- WP never inks the pixel column at the left margin; its caret is one row taller; the strikeout row
  is the layout's value; two line ends differ by one column for double underline and strikeout.
- 11 faces WP would not print under any name tried are unverified.
- Hit-testing and selection rectangles use the page scale, so at other zooms they can be 2 px from
  the letters at the right end of a line.

Speed and memory:
- Resident memory is 2.4 to 2.6 times WP's. At 2 pages 14 of 20 MiB are the program file and libraries.
- Opening 200 pages leaves about 123 ms of CPU work for idle time.
- `fl_scroll`'s repaint of rows uncovered by another window was not seen under Xvfb.

Window:
- 59 menu commands are missing and 34 shallow (Grammatik, Page Border, Drop Cap, cell selection and others).
- Headers, footers, notes and box text are edited in a separate window; WP edits them on the page.
- Print or Export while an editing window is active outputs the part, not its document.
- Footnote New Number Increase/Decrease, WP's Footnote Options and Output Options dialogs.
- Border styles stored by name (Hairline, Shadow, Triple and 16 more) and WP's fill styles.
- Make It Fit assumes line spacing 1 at the start.
- Some mnemonic letters in submenus go to the parent menu (cause is in the bundled FLTK).
- The four rebuilt dialogs were not compared with WP control by control.

## Next steps

1. Phase 13: page contents against WP's PostScript; the horizontal differences on the canvas (widths
   of bold and italic faces, justified spaces); the baseline row at other zooms; replace the
   `f1_1px` gates with exact checks.
2. Phase 11: the `D4 0A` loss above; the remaining `0x88` cases; layout effect of the named codes;
   captions and Delay codes in the gate; then tick the gate.
3. Phase 14: the 59 missing commands, editing on the page, macro commands, the dialogs control by control.
4. Phase 12: confirm the gate over several runs (the owner's tolerance is open); memory.
5. Layout: the `PagedLayout` difference, center tabs, line numbering, the legacy page counts (the
   oracle's own miscounts first).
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
- The check for a file changed by someone else now uses a 128-bit non-cryptographic mark instead of SHA-256 (faster save). Keep that?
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
| Unit and integration tests | `cargo test --workspace` (723 pass; also `--target i686-unknown-linux-gnu -p wp-core -p wp-render`) | nothing |
| Offline suites | each of `scripts/diff_phase{4_replay,5_multipage,5_m2,5_m3,5_m4,9_m1,9_m2,9_m3,9_m4}.py --wp-cli-only` (debug build) | nothing |
| Unedited save | `python3 scripts/test_lossless_roundtrip.py` | corpus |
| Comparison with WP | `python3 scripts/compare_real_files.py oracle`, then `printed`, then `compare` | corpus, Docker, WP |
| WP accepts our files | `python3 scripts/gate_phase10_live.py`, `python3 scripts/gate_phase11_unknown.py` | Docker, WP |
| WP's own print | `python3 scripts/wp_print_reference.py setup` once, then `print` | Docker, WP |
| Letters against WP's | `python3 scripts/glyph_reference.py collect`, then `compare`; `free-setup` for the bundled fonts | Docker, WP |
| Line positions in WP | `python3 scripts/wp_line_probe.py`, `python3 scripts/measure_wp_widths.py` | Docker, WP |
| Window | `scripts/test_{phase3_gui,phase6_gui,phase7_mdi,safe_saving,phase14_gui}_xvfb.py` | Xvfb |
| Speed | `python3 scripts/bench_vs_xwp.py --trials 3 --cpu 0.10 --mem 24 --gate` | Docker, WP, `no-pango` build |
| Random edits | tests `paged_layout`, `paint_fuzz` (also with `PAINT_SYMBOLS=1`), `attr_fuzz` with the settings in notes [28](re/28-performance.md) and [18](re/18-native-outline-encoding.md) | nothing |

The `oracle` step takes hours; its results are kept in `reference/`, which is not in git. To see
what users get, run `compare` from a directory outside the repository with
`WORDEXACT_METRICS=/nonexistent`, so that Corel's fonts are not found. `diff_phase2_visual.py` has no
offline mode. In the window, exit is Shift+Ctrl+F4; Ctrl+Q is Find QuickMark, as in WP. The lab
needs about 20 GB of free disk for parallel builds; a full disk was the cause of several failed
runs on 2027-01-01.
