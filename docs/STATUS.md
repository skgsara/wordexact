# Status and handoff (2027-01-01, after the fourth round)

Where the project stands against its goal, what is still wrong, and how to go on. The plan itself is
[ROADMAP.md](../ROADMAP.md). The goal check that led to this state is
[the audit of 2026-12-31](AUDIT-2026-12-31.md); the earlier one is [here](AUDIT-2026-12-30.md).

**The goal is not met, and no build should be released.** The work from here is Phases 11-15.

## State by goal

| Goal | State | Evidence |
|---|---|---|
| Real files survive | Good | 148/148 WP 6-8 files are byte-identical after an unedited save |
| WP accepts our files | Good on the fixtures | Live WP 8.1 opens, edits and saves 33 of 33 files: `scripts/gate_phase10_live.py`. It shows no `[Unknown]` code in 57 documents, one per feature family, nor in the 54 headers, notes, captions, equations, boxes and Delay codes the script opens, and loses no code: `scripts/gate_phase11_unknown.py` |
| Same text as WP | Nearly | 281/285 old files (WP 4.2/5.x), 49/49 WP 6-8 files, 99/99 shipped templates. Of the four, two lose letters in WP, one loses a stretch of text and its last page there, one is in a format WP does not know |
| Same page counts | Partly | 264/283 old, 48/49 WP 6-8, 99/99 shipped |
| Same line ends | Partly | 95.9% of 133,383 old, 98.8% of 20,306 WP 6-8, 304 of 404 shipped |
| Codes shown raw | Met on the real files | None in the 434 files of the three sets (205 before the third round) |
| Pixel-exact canvas | Not met | First three pages, WP's ink that is ink here too: 14 fixtures 88.5% as users get it and 93.6% with Corel's fonts, 15 real files 72.5% and 89.4%. 1 of 14 fixtures is exact, with Corel's fonts. Most of the rise of the fixtures comes from `phase9_m3_old_boxes`, which is compared as wordexact saves it now, because WP shows nothing of its old codes. `scripts/gate_phase13_canvas.py` compares without tolerance against floors that only rise; that file is one pixel below its floor since the merge |
| PDF parity | Partly | WP 8.1 for Linux has no PDF export; its PostScript is the reference. `scripts/compare_print.py` compares page contents. WP 6-8 files: same page count in 46 of 48, 78.0% of WP's lines at the same baseline. Shipped: 95 of 97, 80.4%. Fixtures: 13 of 14, 86.0% |
| All features | Nearly | 216 menu commands: 210 working, 5 shallow, 1 missing ([note 30](re/30-menu-inventory.md), classified by hand; "working" allows a simpler dialog). 11 of the 28 shipped macros give WP's codes in the parts compared; 17 are not compared or differ |
| Speed and memory | Good on this machine | At 0.10 CPU and 24 MiB no measured step is slower than WP at 2, 40 and 200 pages (`bench_vs_xwp.py --gate` exits 0). Typing 600 characters is not reliably inside the gate: the X server is sometimes slow for both programs. Not measured again after the third and fourth rounds |
| 7 Linux and Windows targets | Good | See "Last CI run" below |
| macOS | Waiting | GitHub's hosted runners; opt-in in CI |
| Packages | Made, not released | `.deb`, `.tar.gz`, `.zip` and a Windows setup program ([note 36](re/36-packaging.md)). See "Last CI run" for the release workflow |

"Same" figures are for a build as users get it: the free fonts in the repository, the widths measured
from live WP for 14 of its faces and its printer faces, and none of Corel's files. **Run comparisons from outside the repository**: inside it the
programs find Corel's fonts in `reference/`, and the figures come out higher (the build before the third
round gives 20,060 line ends there and 19,802 outside). Page counts accept
either the count of WP's window or that of WP's print (they differ in a few files).

Rasterizer figures: 2820 of 2820 base glyphs (3290 of 3290 with 35 px), 78,335 of 78,388 over 285
faces (the 53 left are glyphs a face lacks or code 39 in four symbol faces), and 7,896 of 7,896
bitmaps WP made from the 12 bundled TeX Gyre faces, which are committed and compared in `cargo test`.
A reviewer printed 13,536 more at sizes not in the file; all equal.

## Last CI run

- [CI run 53191455537](https://github.com/skgsara/wordexact/actions/runs/53191455537) of `0cb8965` (File and Tools merged): all jobs green, the digests are equal on the 7 targets
  (this compares wordexact with itself, not with WP).
- [Release run 53191450042](https://github.com/skgsara/wordexact/actions/runs/53191450042) of the same commit: packages for the 7 targets. No draft was made: that needs a version tag
  or `create_draft`.
- The runs of the whole fourth round up to `9b6b95b` fail in the Linux window job, by faults of the checks
  that are repaired after it. Look at the newest run of the pull request.

GitHub's Windows ARM machines show Windows' own page for a Microsoft account over the screen; the window
test ends it there. Once, on `fca53aa`, the program did not end after Shift+Ctrl+F4 on that machine; the cause is
not known, and the test now says more. `.gitattributes` keeps Git for Windows from changing line ends: help pages and tables
are built into the programs. CI runs for pull requests, pushes to `main` and by hand; the release
workflow also when a push changes the packaging.

## What changed in the fourth round (2027-01-01)

Four pieces of work, each checked by a second, independent review against live WP 8.1 with cases of its
own, then merged. The reviews repaired several ways to lose text or damage tables.

- **Graphics ([note 38](re/38-graphics.md)).** Shapes drawn with the mouse, custom boxes and all box commands, graphics styles,
  equations after WP's grammar with the formula WP keeps, charts and drawings that WP's own editors open,
  bar codes, WP's dashes and gradients.
- **Editing ([note 39](re/39-editing-selections.md)).** Cells, rectangles and tabular columns; headers, notes and boxes are edited on the page;
  14 toolbars; Web Page view; Shadow Cursor; Paste Special; QuickCorrect with lists, quotes and links; New Window.
- **Tools ([note 40](re/40-tools-menu.md)).** The five Reference bars, outlines with WP's styles, merge with its dialogs and macros, a
  grammar checker of our own, languages, character maps, an address book, the macro window and many commands.
- **File ([note 41](re/41-file-menu.md)).** Word, RTF, HTML, WordPerfect 4.2 to 5.1 and text converters, templates, Version
  Control in WP's format, linked spreadsheets, mail, remote files, File Manager, WP's Open and Save As menus.

Afterwards the owner's rule was applied: print uses the printer's fonts, files that are open are locked,
and proofreading marks are on at the start, as in a fresh WP.

## What changed in the third round (2027-01-01)

Four pieces of work, each checked by a second, independent review against live WP 8.1, then merged.

- **Native codes (Phase 11).** The heading that lost a `D4 0A` code is repaired, and so are two more
  losses of that kind. Headings 1 to 5 have WP's own codes, and Enter and joining work in them as in WP. `0x88`,
  the Tab key behind text and aligned tabs follow WP. With Reveal Codes closed the keys pass codes
  ([note 18](re/18-native-outline-encoding.md) sections 10 and 11). Every code of the real files is named.
- **Canvas and print (Phase 13).** `compare_print.py` and `gate_phase13_canvas.py` are new and replace the
  `f1_1px` gates. Print places letters in whole printer dots as WP does. Text in a font of the printer is
  drawn in the window with the face WP uses there ([note 29](re/29-glyph-rasterizer.md) section 9.13). Reveal Codes rows are not
  wrapped. Cyrillic is drawn and exported.
- **Format menu (Phase 14, [note 37](re/37-format-commands.md)).** Line numbering, drop caps, page borders and WP's named border and
  fill styles, hidden text, overstrike, printer commands, redline method, two-sided printing, default
  font, note options, QuickFormat and the view switches. Choosing a font or size with text selected
  no longer deletes the text.
- **Release (Phase 15, notes [35](re/35-help.md) and [36](re/36-packaging.md)).** Packages for the 7 targets, a release workflow that makes at
  most a draft, install tests on clean systems, the Help menu with 18 pages of our own, window tests in
  CI, and macro loops as in WP.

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
- Justification, font, size and line spacing set inside one of WP's own headings change the
  automatic style in WP; here they do not (WP drops the change on the next opening).
- `oz/attend.wpt`: a word typed into the prompt of a merge code removes an end mark in the line before. 1,153 of
  1,156 files pass `test_lossless_roundtrip.py --all`; the other two are style files that are not documents.
- Chinese and Japanese letters and emoji have no place in WP's format and become `?` when saved, without a warning.
- Word's `.doc` is read, not written. WordStar was never tried with a real file. Mail, `scp`, `lp` and
  Remote Window were tried only with stand-in scripts.
- Merge: STEPON does not stop for a key; EMBEDMACRO, SYSTEM in tables and WP's merged envelopes are not compared.
- Macros: the table functions DateText and DateValue are missing, and Match commands for fonts know only Off. `Print`
  only makes a trial run unless the macro says otherwise. Boxes, shapes, equations, charts and drawings are not recorded.
- The grammar checker looks at a few neighbouring words: it misses "The dogs is here". On 2.2 million words
  of the corpus it marked 142 places, 2 of them wrongly as far as short extracts show.
- The address book can be read only by its owner, but it is not encrypted.

Layout:
- Legacy page counts: 19 of 283 differ ([note 22](re/22-real-file-comparison.md)). Two of them, `1b128423bf84` and `c9c49537b707`, were
  equal before the merge; in the first a line end that is now right no longer hides another error.
- Advance: text that goes up out of its cell, a note whose Advance does not fit, and Advance Down in a cell higher
  than the rest of the page.
- File `d8226e38bd20`: the header is printed 40 WPU too low.
- The last row of a WP 5.x table with a double line below it can be 48 WPU too high.
- `buscard2.wpt`: lines stand 78 WPU too low. `phase9_m4_data.wpd` has 5 pages, WP prints 4.
- Notes numbered only by WP's system Footnote style show no number.
- In PDF, letters behind a soft hyphen can overlap in a line with substituted characters.
- A caption too long for the page under a box moves the box up; WP makes it lower.

Canvas:
- Real files have far less of WP's ink than the fixtures as users get them, mostly because of other fonts.
- Accented Greek letters are saved and shown in Reveal Codes, but the free fonts have no glyph: a box is drawn.
  With Corel's fonts some Greek capitals have wrong glyphs.
- Pictorial fill patterns are a grey tint. Charts are drawn flat after a change; drawings with curves, groups
  or dashed lines are shown but cannot be opened in the editor.
- Equations: 14 of 149 formulas of the reviewer differ by 3 to 70 units (scripts of scripts under large signs).
- Underline of raised text; single pixels of Outline; redline marks: 3 of 184 in one file elsewhere.
- Synthetic italic differs from WP above about 366 px per em. Fonts with LanguageGroup 1 differ.

Speed and memory:
- Resident memory is about twice WP's; the thesaurus now loads on first use.
- The speed gate was not run after the third and fourth rounds.

Window:
- Not built: Booklet Printing; secondary pages, chapters and volumes in Print; Font Map, Install Fonts, Print Quality and
  Print Color; Generate's two options; parts of Outline Define and the Styles Editor; WP's own menus in Web Page view;
  editing QuickCorrect's QuickLinks and exceptions; some toolbar buttons ([note 39](re/39-editing-selections.md), section 7).
- Each window is a process of its own: changed preferences reach other windows when they are opened again.
- The `no-pango` build, which the packages use, shows boxes for Chinese, Hebrew and Arabic file names.
- `fltk::app::add_handler` of fltk-rs 1.5.24 has a wrong return type: do not use it (see `help.rs`).

## Next steps

1. The fifth round, in four pieces: page counts and print positions; the canvas; macros and the rest of the
   Tools menu; what is left in the window, with a capture of each command beside WP's.
2. Phase 12: run the speed gate several times on a quiet machine; memory.
3. Phase 15: the open question below; macOS.

## Decisions

Settled by the owner:
- Widths measured from WP's output may be included; widths from Corel's or Bitstream's metrics files may not (2026-12-31).
- Bitmaps that WP makes from the free bundled fonts may be committed as test data; nothing made from Corel's fonts (2027-01-01).
- "486/Pentium-class" is an emulated limit: 0.10 of a modern processor. The 32-bit build stays `i686` with SSE2 (2027-01-01).
- The 24 MiB limit is the container's count, as on a machine of 1999 that could drop program pages. Resident memory is still reported (2027-01-01).
- Where WP and wordexact differ, WP decides (2027-01-01). In detail:
  - Print and exports use a PostScript printer's fonts, as WP's print does. Courier of the printer is then
    scaled to every size. The window keeps WP's window, which has Courier in 10 and 12 pt only, so pages
    can end elsewhere on paper than in the window. `--window-fonts` exports with the window's widths.
  - Text at an aligned tab that is too wide runs off the paper in print, with a warning.
  - A box whose OLE object has only a Windows metafile stays empty. The picture stays in the file.
  - Attributes switched in an automatic heading change the style, and WP's opening undoes that.
  - Save writes over a file that another program changed, without a question. A file that is open in
    another window or another wordexact is read-only, as in WP ([note 28](re/28-performance.md)).
  - Old temporary versions above the limit of Version Control are dropped. A name ending in `.doc` gets a
    WordPerfect file. Saving as WP 4.2 writes accented letters as WP 8.1 does.
  - Spell-, Grammar- and Prompt-As-You-Go are on until the user switches them off.
- The widths of 14 display faces measured from live WP are wanted (2027-01-01).
- Packages: the `no-pango` build, no code signing, the id `io.github.skgsara.wordexact` and the maintainer
  line "The wordexact contributors" are right (2027-01-01).
- Five files of `corpus-v1` are circulars of the International Maritime Organization; its copyright is
  stated ([note 03](re/03-corpus-testing.md), section 6) (2027-01-01).

Chosen without the owner, who left it open (2027-01-01):
- The Phase 12 gate fails when the median of a step is slower than WP's by more than 10%, or by more than
  100 ms if that is more (5 ms for one typed character). Runs differ by about 100 ms.

- Macros in a form file are played only after a question with No as the answer of the Enter key. WP does not ask.
- `Mr.` and `vol.` do not make QuickCorrect write a capital behind them. WP writes one.
- A document that becomes a Web page keeps the codes a Web page cannot show. WP drops them.

Open:
- The text of the public release page `corpus-v1` still calls all its files public domain or permissively
  licensed. Stating the copyright is not a permission to publish the five IMO files; a new release could leave them out.

## How to check

A fresh machine has no reference files. Set them up first ([reference/NOTES.md](../reference/NOTES.md)):

```bash
./scripts/setup_reference.sh
python3 scripts/fetch_wpd_corpus.py --from-release
cargo build --workspace && cargo build --workspace --release
```

| Check | Command | Needs |
|---|---|---|
| All tests and offline suites | `python3 scripts/run_checks.py` (1055 tests, 9 suites, about 3 minutes) | nothing |
| Unedited save | `python3 scripts/test_lossless_roundtrip.py` | corpus |
| Comparison with WP | `python3 scripts/compare_real_files.py oracle`, then `printed`, then `compare` | corpus, Docker, WP |
| WP accepts our files | `python3 scripts/gate_phase10_live.py`, `python3 scripts/gate_phase11_unknown.py` | Docker, WP |
| WP's own print | `python3 scripts/wp_print_reference.py setup` once, then `print` | Docker, WP |
| Letters against WP's | `python3 scripts/glyph_reference.py collect`, then `compare`; `free-setup` for the bundled fonts | Docker, WP |
| Line positions in WP | `python3 scripts/wp_line_probe.py`, `python3 scripts/measure_wp_widths.py` | Docker, WP |
| Canvas against WP's window | `python3 scripts/gate_phase13_canvas.py` (`--real`, `--corel-fonts`, `--zoom 75 150`) | Docker, WP the first time |
| Print against WP's | `python3 scripts/compare_print.py print` once, then `compare --as-users` | Docker, WP the first time |
| Codes of a macro in both programs | `python3 scripts/wp_code_probe.py --ours` | Docker, WP |
| Window | `python3 scripts/run_gui_checks.py` (86 parts) | Xvfb |
| Packages | `packaging/linux/build.sh`, `package.py`, `test_install.sh` ([note 36](re/36-packaging.md)) | Docker |
| Speed | `python3 scripts/bench_vs_xwp.py --trials 3 --cpu 0.10 --mem 24 --gate` | Docker, WP, `no-pango` build |
| Random edits | tests `paged_layout`, `paint_fuzz` (also with `PAINT_SYMBOLS=1`), `attr_fuzz` with the settings in notes [28](re/28-performance.md) and [18](re/18-native-outline-encoding.md) | nothing |

The `oracle` step takes hours; its results are kept in `reference/`, which is not in git. To see
what users get, run `compare` from a directory outside the repository with
`WORDEXACT_METRICS=/nonexistent`, so that Corel's fonts are not found. `diff_phase2_visual.py` has no
offline mode. In the window, exit is Shift+Ctrl+F4; Ctrl+Q is Find QuickMark, as in WP. The lab
needs about 20 GB of free disk for parallel builds; a full disk was the cause of several failed
runs on 2027-01-01.
