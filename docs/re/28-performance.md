# Speed and memory against WordPerfect 8.1

How wordexact keeps typing cheap in long documents, how that is checked, and how it compares with
the real program. This note replaces the head-to-head numbers of [note 12](12-performance-mdi-benchmark.md)
and the 16 MiB table of [note 13](13-cross-platform-parity-matrix.md): that benchmark timed its own
`sleep` calls on a 3-page file.

## Results

`python3 scripts/bench_vs_xwp.py --trials 3 --cpu 0.10 --mem 24 --gate`, 2026-12-31, after the work
described under "What was slow". Both programs in the same container image with 0.10 CPU, 24 MiB and
no swap; Corel's fonts; Reveal Codes off at the start; spelling checked while typing. Median of 3.

Wall milliseconds until the work is finished:

| Step | 2 pages | WP | 40 pages | WP | 200 pages | WP | rich | WP |
|---|--:|--:|--:|--:|--:|--:|--:|--:|
| Open | 708 | 4066 | 650 | 4115 | 874 | 4173 | 622 | 4047 |
| Type 600 characters | 201 | 463 | 292 | 370 | 267 | 431 | 384 | 376 |
| One key, alone | 20 | 223 | 16 | 211 | 18 | 215 | 17 | 211 |
| Ctrl+End after an edit | 45 | 125 | **197** | 114 | **978** | 178 | 93 | 196 |
| 10 x Page Down | 226 | 209 | 185 | 297 | 254 | 294 | 176 | 385 |
| 10 x Page Up | 198 | 229 | 181 | 204 | 265 | 389 | **348** | 296 |
| Reveal Codes on | 32 | 31 | 30 | 30 | 36 | 30 | 30 | 29 |
| Reveal Codes off | 32 | 30 | 30 | 29 | 33 | 30 | 29 | 29 |
| Ctrl+End | 30 | 41 | 29 | 111 | 31 | 330 | 29 | 29 |
| Ctrl+Home | 31 | 39 | 30 | 29 | 30 | 29 | 29 | 29 |
| Down held, 60 keys at 30 a second | 2106 | 2038 | 2036 | 2032 | 2089 | 2061 | 2037 | 2036 |
| Scroll arrow, 20 clicks at 30 a second | 669 | 670 | 669 | 669 | 673 | 671 | 669 | 669 |
| Save | 34 | 31 | 30 | 29 | **85** | 32 | 30 | 29 |
| Peak RSS, MiB | 21.9 | 9.3 | 25.5 | 9.5 | 35.4 | 10.7 | 24.0 | 9.9 |

Processor milliseconds of the program plus those of the X server. This is the steadier figure:
under 0.10 CPU a program runs 10 ms and then waits 90 ms, so a wall time can be off by 100 ms, and
four other jobs were using the machine during the run.

| Step | 2 pages | WP | 40 pages | WP | 200 pages | WP | rich | WP |
|---|--:|--:|--:|--:|--:|--:|--:|--:|
| Type 600 characters | 26+25 | 56+101 | 34+93 | 50+102 | 32+21 | 54+62 | 34+62 | 45+68 |
| Ctrl+End after an edit | 6+2 | 24+6 | 28+3 | 20+7 | **111+2** | 28+7 | 16+3 | 28+7 |
| 10 x Page Down | 10+16 | 25+19 | 30+19 | 40+23 | 28+18 | 40+23 | 28+16 | 46+23 |
| 10 x Page Up | 10+12 | 26+23 | 19+15 | 31+26 | 27+19 | 44+28 | 25+16 | 35+23 |
| Reveal Codes on | 5+3 | 4+3 | 5+2 | 4+4 | 5+3 | 4+3 | 5+3 | 4+4 |
| Ctrl+End | 3+3 | 12+5 | 5+3 | 18+5 | 5+3 | 41+11 | 4+2 | 17+6 |
| Down held | 91+69 | 165+81 | 98+67 | 151+72 | 90+63 | 143+75 | 38+48 | 156+69 |
| Scroll arrow | **47+31** | 21+23 | **49+25** | 19+22 | **48+26** | 20+23 | **48+25** | 17+19 |
| Save | 4+3 | 3+1 | 7+3 | 4+1 | **18+3** | 6+1 | 5+2 | 5+1 |

Bold: slower than WP by more than the gate allows (10 % plus 5 ms), so **the gate still fails**. All
trials that ran saved the right text and none ran out of memory. In the first run one of the three
trials of wordexact at 40 pages ended before its window appeared; why is not known (the container
was gone, and its output with it). The 40-page columns are from a second run of that size alone, in
which all three trials ran.

A second run on 2027-01-01 (2 trials, 40 and 200 pages, after the repair of the caret beside a
box) failed the same steps and no other: Ctrl+End after an edit 176 ms against 109 at 40 pages and
1012 ms, 106+3 ms CPU against 196 ms, 28+7 at 200; the scroll arrow 47+25 and 49+25 ms CPU against
19+23 and 18+22; Save at 200 pages 81 ms, 16+2 ms CPU against 31 ms, 6+1. All four trials of
wordexact showed a window.

Before this work, on the same day and machine (program CPU, ms): Ctrl+End after an edit 36 at 40
pages and 150 at 200; 10 x Page Down 63 and 63; Reveal Codes on 11 and 11; Ctrl+End 11 and 16; Save 9
and 33; layout left for idle time after opening 187 at 200 pages, now 122.

## What was slow, and what was done

Found with callgrind, with `time_the_steps` and with single trials of the benchmark; see
[the check of 2026-12-31](../AUDIT-2026-12-31.md).

- **An edit on the first page threw the whole layout away.** `PagedLayout::sync` took "no exact
  page" for "no layout", and that is the state right after an edit that the first page has read.
  One character typed at the start of 200 laid-out pages laid out 203 pages; now it lays out fewer
  than 10, and the pages behind are confirmed.
- **Page Up and Page Down drew a picture for every key in the queue.** They now wait for the frame
  like the arrow keys (`UiAction::waits_for_frame`).
- **Every move of the caret laid its page out again** to learn where the caret is. A page that has
  its lines now gives the caret from them (`paged::caret_from_lines`) in the two cases that are
  certain: a character that has a glyph, and the end of a line with nothing but spaces before it.
  Everything else (codes, tabs, cells that repeat on the next page, the end of the document) is
  still asked of a layout. The last line of text beside a graphics box is made as high as the box
  after the caret got its height, so a line remembers how much it grew (`LayoutLine::grown_wpu`)
  and the caret read from it keeps the height of the text; without that, a caret moved onto such
  a line was drawn as high as the box. On the corpus (WP 5.x and WP 6 to 8), the shipped files as
  WP saved them and the fixtures the two agree for all 1,027,103 carets that were read, of
  1,229,485 tried (2027-01-01, 60 tokens a page and the ends of every line).
- **Scrolling away from the caret laid the pages in the window out again for every frame**, and
  every frame laid out page 1. The window's pages keep their lines until the window has moved on
  (`PagedLayout::keep_window`), and an empty range of pages no longer means page 1.
- **Layout asked the font for every character**: two searches for "Bold" and "Italic" in the name
  of the font, the line height, and the width. `measure::CachedMetrics` answers from the last two
  styles while one page is laid out. A line of pending items gets the room of a line at once.
  A page of the 40-page document now takes 5.4 million instructions to lay out; the share of the
  font questions fell from about a third to about an eighth.
- **Frames.** Rectangles are filled a row at a time. The spelling of a page is checked once for a
  revision of the document and of the dictionary, not for every frame. A scroll moves the rows of
  the picture and paints only the strip that comes in.
- **Saving** walked every token through four nested iterators, twice (`PatchedTokens` now), read
  the file back and hashed it to see whether somebody else had changed it, and hashed the new bytes.
  The file is now read back only if its size or time differ from those it had when we last read or
  wrote it; a time in whole seconds is not trusted. The window between our write and the look at
  its time is far shorter than the one between the check and the write that was there before.
- **The 700 ms save of "rich"** was not the save: layout put off for idle time began within the
  second of silence that ends the step. A save now counts as activity, and the benchmark waits for
  such work before it saves.

## Still slower than WP

- **Ctrl+End after an edit, at 40 and 200 pages.** The 600 characters typed before it have moved
  every page break, so every page is laid out again: 0.55 ms of processor time a page, 111 ms at
  200 pages against WP's 28. WP keeps the line ends of a paragraph in the document (soft returns)
  and only has to count lines; wordexact breaks every line again. What would help: line ends kept
  for a paragraph whose text and state have not changed, or a layout of unseen pages without
  glyphs (`finalize_line_core` is 16 % of a page, `make_char_pending_item` 26 %, copies of
  `LayoutState` at every space 5 %). Layout in idle time begins only after 2 s without a key, at
  2 pages every 20 ms; starting sooner would help here, but its bursts would count against the keys.
- **The scroll arrow.** The picture is made by moving rows, but the whole pane is still sent to the
  X server through `fl_draw_image` for every step (2.4 ms of the program a click against 1.0).
  WP copies the area inside the server. This step is new in the benchmark; a click scrolls 24 px
  here and 20 px in WP.
- **Saving 200 pages**: 18 ms against 6 in the run above. The encoder was changed once more after
  it (a plain loop once nothing is left to replace); a run of 200 pages alone then gave 50 ms and
  15+2 ms against WP's 29 ms and 6+1 ms. Of 159 million instructions before that last change, 44
  million were the one SHA-256 of the new bytes (65 instructions a byte); the rest is encoding
  and several more passes over the tokens (codes to complete, paragraph styles, merge codes).
- **10 x Page Up in "rich"** by wall time only (348 ms against 296); it used less processor time
  than WP (25+16 ms against 35+23).
- **Memory** is 2.3 to 3.3 times WP's. At 200 pages 10.2 of 17.5 MiB of the program's own memory
  are the tokens, 16 bytes each; 14.8 MiB are the program file and libraries. An 8-byte token would
  save 5.1 MiB at 200 pages; it was not tried, because every variant with a pointer needs the
  pointer and a tag, so codes would have to move into a table of their own.

## Design

- **`PagedLayout`** (`crates/wp-core/src/layout/paged.rs`). `layout_single_page` is a black box: a
  start token and a state give one page and the next start and state. `head` pages are known to be
  exact; `tail` pages are left from before the edit and wait to be confirmed. Once a new page ends
  as the old one did, in the same state, the rest of the tail is right again. Only pages in the window and
  next to the caret keep their glyphs. Pages further on are laid out in idle time; anything that
  needs them all (printing, Go To) finishes the layout first. A page that has its lines tells where
  the caret is without a layout when that is certain (`caret_from_lines`), and the pages of the last
  window keep their lines until the next window is known (`keep_window`).
- **The font** is asked once for each style and character while a page is laid out
  (`measure::CachedMetrics`). The cache lives for one call of `layout_single_page`, so a font that
  changes between calls is never answered for from memory.
- **Typing** (`wp-gui`). A key changes the document at once; the picture is drawn once per frame.
  Mouse, paste and focus events first draw what is pending. Menus, bars and rulers are changed only
  if what they show has changed.
- **Spelling** is checked for the visible pages only, once for a revision of the document and of
  the dictionary (`PageRenderer::spell_spans_in`).
- **Scrolling** moves the rows of the picture (`PixelBuffer::scroll_rows`), paints the strip that
  comes into the window, and then compares the pages as any other frame does. The whole pane is
  still sent to the window.
- **Tokens** hold rare codes in a box; the gap buffer is one allocation; font names are interned.
- **Searching** reads the text one character at a time, and the clipboard and the undo history hold
  plain characters as text, not as tokens (`CopiedText`). Cut deletes without a list of the tokens
  that go (`delete_range_quietly`), Paste of text with simple codes puts it into the document one
  token at a time (`insert_copied_from`), Undo and Redo do the same, and a gap buffer whose hole has
  become larger than half its text gives the room back. Peak RSS without a limit, 200 pages: Cut
  35.9 MiB (was 66.6), Paste 37.7 MiB (was 87.5); after the Cut the program holds 25.9 MiB. The
  document itself takes 31.0 MiB when opened, so neither fits into 24 MiB of resident memory.
- **Saving** needs only the page count and the places of tabs and page breaks (`SaveLayout`), so no
  page is laid out again for it. The tokens are encoded in one pass through `PatchedTokens`. The
  file is read back before a save only if its size or time are not those we left it with.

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
| `the_window_shows_a_complete_layout_painted_from_scratch` (`crates/wp-gui/src/paint_fuzz.rs`) | every pixel of the window | `PAINT_DOCS`, `PAINT_FIRST_SEED`, `PAINT_SEEDS`, `PAINT_ROUNDS`, `PAINT_FONTS`, `PAINT_SYMBOLS` |

`PAGED_DOCS` and `PAINT_DOCS` are folders separated by colons. `cargo test` runs a short version on
the fixtures. `time_the_steps` (ignored) prints, without a window, the time, the processor time and
the pages laid out for each step on the file in `PAINT_DOC`; `PAINT_ONLY` names the steps wanted and
`PAINT_SPELL` turns spelling on. Each step is the command and then one frame, as in the window.
`PAINT_SYMBOLS` runs the paint test with View > Show ¶ on. Its first run (2027-01-01, seeds 71 to
74, 80 rounds, fixtures) found marks left behind or missing in 3 of 60 runs: a line was painted
again only when its glyphs changed, and a code can come or go under the same glyphs. The lines are
now compared by their marks too (`page_diff_vertical_band`).

Other checks of the same kind:

| Test | Compares |
|---|---|
| `a_caret_read_from_the_lines_is_the_caret_of_a_layout` (`layout/paged.rs`; `PAGED_DOCS`, `PAGED_CARETS`) | a caret read from the lines with the caret of a layout of the page |
| `a_scroll_moves_the_rows_and_paints_the_strip_that_comes_in` (`wp-render`) | a scrolled picture with one painted from scratch |
| `pasting_copied_text_equals_inserting_its_tokens` (`tests/long_text.rs`) | document, caret and undo step of both ways to paste |
| `deleting_quietly_equals_deleting_with_the_tokens_given_back` (`tests/long_text.rs`) | document, caret, undo step, Undo and Redo of both ways to delete |
| `a_caret_beside_a_box_has_the_height_of_its_text` (`layout/paged.rs`) | carets beside a box in columns with those of a full layout |
| `patched_tokens_are_those_of_the_chain_of_iterators` (`document.rs`) | the tokens that are saved |
| `cutting_and_pasting_a_long_text_takes_little_memory` (`tests/long_text.rs`) | bytes allocated for Cut, Paste, Undo and Redo |

Last run with larger settings, 2026-12-31: `paged_layout` with 2 seeds and 40 rounds on the corpus,
the shipped templates and the fixtures; `paint_fuzz` with Corel's fonts, 3 seeds and 60 rounds on the
same files (372 runs); both without a difference. The layout as JSON (with and without Corel's
fonts), the PostScript, the bytes of an unedited save and of a save after typing were the same as
those of the program before this work for 66 files (330 comparisons).

Review of 2027-01-01, other seeds: `paged_layout` with 172 seeds and 60 rounds on the fixtures and
2 seeds and 50 rounds on the WP 6 to 8 corpus and the shipped files; `paint_fuzz` with Corel's fonts, 6 seeds and 80
rounds on the WP 6.1 to 8 corpus, the shipped files and the fixtures (780 runs), and with the
built-in widths, 12 seeds and 150 rounds (216 runs). The third seed of the first run found the
caret that was as high as a box (above); after its repair all ran without a difference.

They found, among others: Delay Codes lost after an edit on the page before; a caret claimed by a
later page; old spelling marks on unchanged lines; an empty window beyond the estimated end; and
a caret as high as the box beside its line.

On 427 files (corpus, shipped templates and fixtures), the bytes saved and the PostScript written
after typing a sentence equal those of the version before this work.

## The benchmark

`scripts/bench_vs_xwp.py` sends keys with xdotool and waits until both the program and the X server
have been quiet for 0.6 s; the last burst of CPU ends the step. X server CPU is reported apart. It
reads the saved file back. `--gate` exits with 1 if a step is slower by more than 10 % plus 5 ms,
text is lost or the program is killed; **it fails today** for the steps above. It needs the
reference files and Docker, so it does not run in CI.

- A burst is CPU within one look of 10 ms above a threshold: 0.7 ms, or half as much again as the
  largest burst seen while the program idles for 3 s, if that is more (at most 3 ms). A blink of
  the caret costs the X server 0.45 to 1.06 ms and used to end up on either side of 0.7.
- Work that a program puts off until it is idle is waited for before the steps it could fall into,
  and reported as "work left for idle time": after opening, after the edits, and before saving.
- Held Down sends 60 keys at 30 a second, so its wall time is mostly the 2 s of sending; compare the
  processor time. The scroll arrow is clicked 20 times at window coordinates found on screenshots
  of both programs on the 1024x768 screen (`SCROLL_ARROW`); they are wrong for other window sizes.
- `time_the_steps` and callgrind count the same work without a window and without the limit; on a
  machine that others use, only instruction counts repeat.
