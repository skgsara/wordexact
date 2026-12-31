# Speed and memory against WordPerfect 8.1

How wordexact keeps typing cheap in long documents, how that is checked, and how it compares with
the real program. This note replaces the head-to-head numbers of [note 12](12-performance-mdi-benchmark.md)
and the 16 MiB table of [note 13](13-cross-platform-parity-matrix.md): that benchmark timed its own
`sleep` calls on a 3-page file.

## Results

`python3 scripts/bench_vs_xwp.py --trials 3 --cpu 0.10 --mem 24 --gate`, 2026-12-31. Both programs in
the same container image with 0.10 CPU, 24 MiB and no swap; Corel's fonts; Reveal Codes off at
the start; spelling checked while typing. Median of 3, wall milliseconds until the work is finished.

| Step | 2 pages | WP | 40 pages | WP | 200 pages | WP | rich | WP |
|---|--:|--:|--:|--:|--:|--:|--:|--:|
| Open | 651 | 4239 | 766 | 4293 | 1134 | 4758 | 797 | 4275 |
| Type 600 characters | **491** | 388 | 325 | 567 | 424 | 456 | 421 | 378 |
| One key, alone | 18 | 216 | 18 | 217 | 18 | 216 | 18 | 213 |
| Ctrl+End after an edit | 44 | 190 | 162 | 169 | **1407** | 294 | 116 | 197 |
| 10 x Page Down | 176 | 186 | **479** | 388 | **683** | 399 | 367 | 390 |
| Reveal Codes on | 31 | 35 | 32 | 32 | 37 | 32 | 31 | 31 |
| Ctrl+End | 31 | 30 | 32 | 114 | 32 | 417 | 33 | 114 |
| Save | 30 | 33 | 31 | 31 | **137** | 32 | 31 | 30 |
| Peak RSS, MiB | 21 | 9 | 25 | 9.5 | 35 | 11 | 24 | 10 |

"rich" is about 20 pages with tables, footnotes and changes of font and attributes. Bold: clearly
slower than WP in this run. All trials saved the right text and none ran out of memory.

- Under 0.10 CPU a program runs 10 ms and then waits 90 ms, so a wall time can be off by 100 ms. Two
  runs gave 276 and 491 ms for typing at 2 pages, and 397 and 479 ms for Page Down at 40. CPU time
  is steadier: typing 600 characters takes 36 ms plus 94 ms in the X server, against 50 plus 106.
- Before this work the same steps took, at 2 pages, 22,000 ms for the 600 characters; at 40 pages
  they did not finish in 120 s, and the 24 MiB limit killed the program (peak RSS 68 MiB).

**Still slower than WP:** going to the end of a 200-page document after an edit at its start, since all
later pages are laid out again (about 0.7 ms each); saving 200 pages (24 against 9 ms CPU: a new
document is encoded whole, and its SHA-256 is kept to notice changes by others); Page Down in
long documents (6-7 against 5 ms CPU each, with the X server). **Memory** is 2.3 to 3.3 times WP's, of which about
10 MiB are shared libraries and the program file. The container counts less (11 MiB at 40 pages) because file pages can be dropped.
RSS above the 24 MiB limit is possible for the same reason.

## Design

- **`PagedLayout`** (`crates/wp-core/src/layout/paged.rs`). `layout_single_page` is a black box: a
  start token and a state give one page and the next start and state. `head` pages are known to be
  exact; `tail` pages are left from before the edit and wait to be confirmed. Once a new page ends
  as the old one did, in the same state, the rest of the tail is right again. Only pages in the window and
  next to the caret keep their glyphs. Pages further on are laid out in idle time; anything that
  needs them all (printing, Go To) finishes the layout first.
- **Typing** (`wp-gui`). A key changes the document at once; the picture is drawn once per frame.
  Mouse, paste and focus events first draw what is pending. Menus, bars and rulers are changed only
  if what they show has changed.
- **Spelling** is checked for the visible pages only.
- **Tokens** hold rare codes in a box; the gap buffer is one allocation; font names are interned.
- **Searching** reads the text one character at a time, and the clipboard holds plain characters as
  text, not as tokens: Find, Replace and Select All + Copy in 200 pages stay within 24 MiB. Cutting or
  pasting all 200 pages does not (52 and 76 MiB): the tokens and their copy for Undo take 16 bytes each.
- **Saving** needs only the page count and the places of tabs and page breaks (`SaveLayout`), so no
  page is laid out again for it.

`layout_single_page` must stay a function of its arguments. A new field in `LayoutState` that holds
a token number must be moved in `LayoutState::shift_tokens`, as `table_resume.table_start_tok` and
`forced_page_at` are. Besides the tokens of its own text a page depends on the token before it, which
decides whether an empty line at its top is hidden (`page_end::token_before`).

## Checks

Speed must not change a result, so two random tests compare with work done from scratch. Both edit
fixtures or real files with typing, deletion, undo, codes, tables, notes, columns, boxes, labels
and merge codes.

| Test | Compares | Settings |
|---|---|---|
| `paged_layout_equals_full_layout_after_edits` (`crates/wp-core/tests/paged_layout.rs`) | pages, caret, moves up and down, saved bytes | `PAGED_DOCS`, `PAGED_FIRST_SEED`, `PAGED_SEEDS`, `PAGED_ROUNDS` |
| `the_window_shows_a_complete_layout_painted_from_scratch` (`crates/wp-gui/src/paint_fuzz.rs`) | every pixel of the window | `PAINT_DOCS`, `PAINT_FIRST_SEED`, `PAINT_SEEDS`, `PAINT_ROUNDS`, `PAINT_FONTS` |

`PAGED_DOCS` and `PAINT_DOCS` are folders separated by colons. `cargo test` runs a short version on
the fixtures. `time_the_steps` (ignored) prints times without a window for the file in `PAINT_DOC`.

They found, among others: Delay Codes lost after an edit on the page before; a caret claimed by a
later page; old spelling marks on unchanged lines; and an empty window beyond the estimated end.

On 427 files (corpus, shipped templates and fixtures), the bytes saved and the PostScript written
after typing a sentence equal those of the version before this work.

## The benchmark

`scripts/bench_vs_xwp.py` sends keys with xdotool and waits until both the program and the X server
have been quiet for 0.6 s; the last burst of CPU ends the step. X server CPU is reported apart. It
reads the saved file back. `--gate` exits with 1 if a step is slower by more than 10 % plus 5 ms,
text is lost or the program is killed; **it fails today** for the steps above. It needs the
reference files and Docker, so it does not run in CI.
