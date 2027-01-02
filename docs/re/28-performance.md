# Speed and memory against WordPerfect 8.1

How wordexact keeps typing cheap in long documents, how that is checked, and how it compares with
the real program. This note replaces the head-to-head numbers of [note 12](12-performance-mdi-benchmark.md)
and the 16 MiB table of [note 13](13-cross-platform-parity-matrix.md): that benchmark timed its own
`sleep` calls on a 3-page file.

## Results

`python3 scripts/bench_vs_xwp.py --trials 3 --cpu 0.10 --mem 24 --gate`, 2027-01-01, after the
second round of work described under "What was slow" (commit `38bd525`). Both programs in the same
container image with 0.10 CPU, 24 MiB and no swap; Corel's fonts; Reveal Codes off at the start;
spelling checked while typing. Median of 3. Other jobs used the machine's four processors during
the run.

Wall milliseconds until the work is finished:

| Step | 2 pages | WP | 40 pages | WP | 200 pages | WP | rich | WP |
|---|--:|--:|--:|--:|--:|--:|--:|--:|
| Open | 670 | 3872 | 707 | 4046 | 899 | 4160 | 635 | 4070 |
| Type 600 characters | 188 | 464 | 216 | 455 | 267 | 365 | 290 | 366 |
| One key, alone | 22 | 214 | 19 | 213 | 17 | 212 | 17 | 213 |
| Ctrl+End after an edit | 46 | 198 | 43 | 97 | 42 | 206 | 63 | 197 |
| 10 x Page Down | 167 | 171 | 205 | 308 | 208 | 296 | 188 | 392 |
| 10 x Page Up | 168 | 180 | 207 | 379 | 195 | 204 | 205 | 295 |
| Reveal Codes on | 30 | 31 | 30 | 30 | 30 | 29 | 30 | 30 |
| Reveal Codes off | 31 | 30 | 30 | 30 | 29 | 30 | 30 | 30 |
| Ctrl+End | 30 | 30 | 30 | 40 | 29 | 328 | 30 | 122 |
| Ctrl+Home | 30 | 32 | 30 | 29 | 29 | 30 | 30 | 29 |
| Down held, 60 keys at 30 a second | 2044 | 2049 | 2045 | 2054 | 2039 | 2035 | 2038 | 2041 |
| Scroll arrow, 20 clicks at 30 a second | 670 | 670 | 670 | 672 | 669 | 669 | 670 | 669 |
| Save | 30 | 30 | 29 | 29 | 29 | 30 | 30 | 30 |
| Peak RSS, MiB | 22.0 | 9.3 | 24.0 | 9.6 | 27.3 | 10.7 | 23.3 | 9.8 |
| Peak of the container's count, MiB | 7.2 | 5.1 | 9.2 | 5.1 | 15.0 | 7.6 | 8.3 | 4.9 |

Processor milliseconds of the program plus those of the X server. This is the steadier figure:
under 0.10 CPU a program runs 10 ms and then waits 90 ms, so a wall time can be off by 100 ms.

| Step | 2 pages | WP | 40 pages | WP | 200 pages | WP | rich | WP |
|---|--:|--:|--:|--:|--:|--:|--:|--:|
| Type 600 characters | 28+22 | 54+96 | 32+93 | 58+60 | 35+39 | 51+99 | 36+93 | 51+104 |
| Ctrl+End after an edit | 6+3 | 24+8 | 9+3 | 18+7 | 11+3 | 29+7 | 17+3 | 30+9 |
| 10 x Page Down | 9+15 | 26+21 | 29+17 | 41+24 | 29+17 | 41+23 | 27+17 | 47+24 |
| 10 x Page Up | 12+17 | 23+21 | 28+18 | 42+28 | 28+17 | 31+27 | 25+17 | 36+24 |
| Reveal Codes on | 4+2 | 4+4 | 5+3 | 4+4 | 5+3 | 4+4 | 5+3 | 4+4 |
| Ctrl+End | 4+3 | 12+6 | 5+3 | 18+6 | 5+2 | 42+10 | 4+3 | 18+6 |
| Down held, 60 keys at 30 a second | 50+58 | 155+83 | 51+56 | 149+68 | 51+53 | 154+74 | 28+45 | 158+75 |
| Scroll arrow, 20 clicks at 30 a second | 14+17 | 22+22 | 16+17 | 20+23 | 16+16 | 19+23 | 14+17 | 19+22 |
| Save | 3+2 | 3+1 | 4+2 | 4+1 | 7+2 | 6+1 | 4+2 | 5+1 |

**The gate passes in this run** (`--gate` exits with 0: no step slower than WP by more than
10 % plus 5 ms in wall or processor time, all text saved, nothing killed). It is the first run
that does. Two things make a single run say less than it seems:

- Typing 600 characters has two outcomes for *both* programs, and which one a trial gets does not
  depend on the program: in 41 of 92 trials of this day the X server needed 60 to 180 ms for the
  step instead of 20 to 35. By outcome, the medians of all trials are: wordexact 198 ms and
  30+22 ms CPU (30 trials) or 309 ms and 36+94 (16 trials); WP 377 ms and 46+31 (21 trials) or
  374 ms and 51+100 (25 trials). With three trials a size the median can fall on either side for
  either program: the run before this one (same code but for the pacing of frames, below)
  failed the gate for this step at 2 and 40 pages (410 ms against 365; 459 ms and 34+90 against
  356 and 45+31), and in the table above 40 pages pass with 32+93 against 58+60. What the X
  server does in those trials was not found.
- Wall times differ by up to 100 ms between trials. A run of 5 trials at 2 and 40 pages, before
  the pacing of frames was changed, failed only 10 x Page Up at 2 pages by wall time (231 ms
  against 193, with 10+16 ms CPU against 23+20).


The steps that the round before was slower in, on the same machine, before and after
(median of 3; wordexact before, wordexact now, WP now):

| Step | before | now | WP |
|---|--:|--:|--:|
| Ctrl+End after an edit, 40 pages, wall | 217 | 43 | 97 |
| the same, program CPU | 27.7 | 9.3 | 17.8 |
| Ctrl+End after an edit, 200 pages, wall | 967 | 42 | 206 |
| the same, program CPU | 106.9 | 10.9 | 28.9 |
| Scroll arrow, 200 pages, program + X CPU | 49.8+26.3 | 15.7+16.3 | 18.9+23.1 |
| Save, 200 pages, wall | 102.5 | 29.4 | 29.5 |
| the same, program + X CPU | 17.2+2.6 | 7.4+2.1 | 6.1+1.4 |
| 10 x Page Up, 200 pages, wall | 320 | 195 | 204 |
| Peak RSS, 2 / 40 / 200 pages / rich, MiB | 22.0 / 25.5 / 35.3 / 24.1 | 22.0 / 24.0 / 27.3 / 23.3 | 9.3 / 9.6 / 10.7 / 9.8 |
| Peak of the container's count, MiB | 7 / 10.9 / 22.9 / 9.1 | 7.2 / 9.2 / 15.0 / 8.3 | 5.1 / 5.1 / 7.6 / 4.9 |

All trials saved the right text, none ran out of memory, and every trial showed a window.

The results of 2026-12-31, before this round, are in the history of this file.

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

Second round, 2027-01-01 (instruction counts from callgrind on the 200-page document, times from
`time_the_steps` on the machine without a limit):

- **Ctrl+End after an edit laid every page out again**, character by character: 203 million
  instructions and 96 ms for 197 pages. The line ends of plain paragraphs are now kept from one
  layout to the next (`layout/kept_lines.rs`, under "Design"), so a page whose paragraphs have
  only moved is put together from known lines: 6 ms for the same 197 pages, 0.03 ms a page.
- **Every step of a scroll sent the whole pane to the X server.** The canvas now calls FLTK's
  `fl_scroll`, which copies the rows that stay inside the server (`XCopyArea`; `BitBlt` on
  Windows), and sends the strip that comes in, the place the caret had, and whatever else the
  frame changed (`RowsMoved`). Per click the program needs 0.75 ms instead of 2.5 and the server
  0.85 instead of 1.3.
- **Saving read every token several times**: 135 million instructions at 200 pages. One SHA-256 of
  the new bytes was 44 million of them; a 128-bit checksum that is not cryptographic takes its
  place (1 million), and since 2027-01-01 nothing does. The passes for file names, short codes, table
  numbers, paragraph styles and unpaired codes read only the codes of the document now, which the
  token buffer can list without a look at the text, and the text is written as bytes straight from
  the buffer. 51 million instructions were left before the last two of these steps, which were
  measured by time only: `save_as` takes 4.7 ms instead of 15.3.
- **A token took 16 bytes.** In a document it takes 4 now (`TokenBuffer`, under "Design"): 7.6 MiB
  less at 200 pages.
- **Memory used while a file is read stayed with the program.** The list of 16-byte tokens that a
  file is read into is taken over in pieces and shrinks as the buffer grows, and after a file is
  opened the C library is asked to give back what is free (`malloc_trim`; glibc only). At 200 pages
  the program holds 9.7 MiB of its own after opening instead of 13.8.
- **A frame that was stopped counted as a slow frame.** Frames keep three times the cost of
  the last one apart, and the cost was the time that had passed. With a tenth of a processor the
  program is stopped for 90 ms now and then; a frame that met such a stop held the next one back
  by up to 250 ms while the processor was free. The cost is now the time the thread ran
  (`WorkClock`, Linux; elsewhere as before). In the trials where the X server is busy (see
  "Results") typing 600 characters took 195 to 305 ms after the change and 256 to 691 before.

## Still slower than WP

No step, in the run above. What is left:

- **Memory.** Resident memory is 2.4 to 2.6 times WP's (22.0 / 24.0 / 27.3 / 23.3 MiB against 9.3
  / 9.6 / 10.7 / 9.8); the container's count is 1.4 to 2.0 times WP's and stays under the 24 MiB
  limit (15.0 MiB at 200 pages, 22.9 before). Where it is, measured from `/proc/<pid>/smaps` on
  the machine without a limit after opening and Ctrl+End (`wp-gui`, no-pango build):

  | | 2 pages | 200 pages |
  |---|--:|--:|
  | Resident, MiB | 19.6 | 23.9 |
  | Program file (6.3 MiB of code, 3.1 MiB of data in the file) | 8.2 | 8.1 |
  | Libraries and font files (libc 1.6, X11 0.8, FreeType 0.7, fontconfig and others) | 6.0 | 6.0 |
  | Heap | 2.7 | 6.5 |
  | Other memory of its own (the picture of the pane is 1.9) | 2.6 | 3.3 |

  The document at 200 pages is 2.5 MiB of tokens (10.2 before) and about 2 MiB of what the
  layout keeps of each page: start state, size and kept lines. Before this round the program
  held 13.8 MiB of its own at 200 pages after opening (17.5 before the tokens became
  smaller); it holds 9.7 now. Two thirds of what is resident at 2 pages is the program
  and its libraries, which a machine short of memory can drop and read again. Of the code,
  `wp-core` is 2.7 MiB, FreeType 0.5, `wp-gui` 0.5, `wp-render` 0.4 (symbol sizes of a build with
  symbols). Not done: a smaller program (which parts of the code a session touches was not
  measured), the glyph cache (512 KiB at most), reading a file straight into the token buffer
  instead of a list of 16-byte tokens first (the peak while opening 200 pages).
  Looked at again on 2027-01-01 (release `no-pango` build, 2-page document, no limit), idle after
  opening: 20.1 MiB resident. Of it 14.1 are unchanged pages of files: the program 7.6, libraries 5.3,
  fontconfig's caches and font files 1.1. The program's own memory is 6.0: heap 3.5, the picture of
  the pane 1.9. Two findings:

  - Most of the mapped file pages are needed only at the start. Typing, moving and drawing afterwards
    touched 1.8 MiB of the program file. When the mappings were dropped after the start (a test with
    `madvise(MADV_DONTNEED)`), resident memory fell to 8.9 MiB and was 14.4 after typing. This is
    **not** built in: the peak stays the same, the pages are in the file cache either way, and the
    system can already take them back. It would change the number and not the machine.
  - The thesaurus took 0.5 MiB from the start and is now made when a word is looked up. Idle: 19.7 MiB
    resident, 5.5 of its own. With 0.10 CPU and 24 MiB (`bench_vs_xwp.py`, one or two trials each) the
    container's count at 2 pages went from 7.2-7.5 to 6.4-6.6 MiB; at 200 pages it did not change (15.2
    and 15.5), and peak resident memory did not change beyond the spread of the runs (21.1-22.2
    before, 22.1-22.3 after, at 2 pages).

  What is left of its own memory and could go without more work for each key: nothing large. The
  picture of the pane (1.9 MiB) is what makes a key cheap, parsed fonts are 0.6, font metrics 0.25.
- **Opening leaves work for idle time**: 123 ms of processor time at 200 pages, which starts 2 s
  after the last key. Kept lines do not help a first layout.
- **The first layout of a page** still costs what it did, about 0.5 ms: typing in a long paragraph
  measures its page for every frame.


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
- **Kept lines** (`crates/wp-core/src/layout/kept_lines.rs`). WP keeps the soft returns of a
  paragraph in the document; wordexact keeps them beside it. A *run* is what the layout made of a
  stretch of plain characters that it met with an empty line and that a hard return ends: for each
  line where the next one starts, which token the layout was looking at when it ended the line,
  its height before and after line spacing, and its baseline. Runs belong to a `PagedLayout`, are
  moved with the tokens behind an edit and dropped when an edit touches them
  (`KeptLines::edit`). `layout_single_page` makes runs whenever it measures such a paragraph, and
  uses them when the page is wanted only for its size and its end (`LayoutScratch::sparse`): the
  lines are then placed without glyphs, the page says so (`SinglePageOutcome::sparse`), and
  `PagedLayout` keeps only its outline. A page that is shown is always measured in full.
  What a run depends on, and how each is answered for:
  - The characters: a run holds nothing but `Token::Char` and its `Token::HardReturn`.
  - The formatting: the whole `LayoutState` at the first line is kept with the run and must be
    equal, except the page number, the other numbers of the page and the place of a Force Page
    code (`PageBound`), which differ from page to page and which no character reads. The
    margins, justification and line spacing of the first line are kept as well.
  - What stands around the paragraph: a run is neither made nor used while the page has a box,
    beside boxes, in columns, in a table cell, in a note, inside a paragraph border, a hyperlink
    or hidden text, after a Cancel Hyphenation code, while a number or a merge command is being
    written out, or with kerning (`is_plain_body` and the conditions at the one place in
    `layout_single_page` where a run starts).
  - Where the page ends: the fast path asks the same question as the slow one, line by line, with
    the height that the run kept (`overflows_page`), and leaves the loop in the same state when
    the answer is yes: the same token, the same start of the next page. Widow/Orphan, Block
    Protect, centered pages, footnotes and everything else after the loop see the same lines,
    only without glyphs.
  - Where a run is entered: at its first line, or at a later one, by a page that starts there or by
    a layout that has measured the lines before. That is right because a run is only kept if each
    of its lines starts as a page would start there: the words carried over from the line before
    fit on it (a first-line indent can make that false; such a paragraph gets no run).
  Pages likely to be shown (those of the view being made, of the last window, and the one that
  should hold the caret) are laid out in full at once; a wrong guess costs a second layout and
  changes nothing else.
- **Scrolling** moves the rows of the picture (`PixelBuffer::scroll_rows`), paints the strip that
  comes into the window, and then compares the pages as any other frame does. The renderer tells
  what it did (`RenderedView::moved`: the rows, the distance, and up to five rectangles painted
  afterwards: the strip, the place where the old caret is now, changed lines, the Reveal Codes
  pane, the new caret). `AppState::take_frame_move` passes that on if exactly one frame was made
  since the last draw, and the canvas then calls `fl_scroll` and sends only the rectangles.
  `fl_scroll` asks through a callback for what it could not copy (rows that were under another
  window, or everything if the window is scaled by a fraction). `fltk-sys` 1.5.24 has no binding
  for it, so `canvas.rs` names the C++ symbol as each compiler spells it; the three spellings were
  taken from `clang++ -target`, and only the Itanium one (Linux, macOS, MinGW) was linked and run
  here. Every other frame is sent as before.
- **Tokens** of a document take four bytes each (`crates/wp-core/src/token_buffer.rs`). A
  `TokenBuffer` is a gap buffer of numbers: a character below U+3000 and each of the five plain
  codes (hard and soft return, tab, hard space, hard page) stands for itself, and every other
  token is kept in a list that its number points into. Reading gives `&Token` as before, for the
  plain ones from a table that is part of the program (196 KiB, of which only the pages that are
  read take memory). Outside a document a `Token` is what it was: 16 bytes, 8 on 32-bit. The
  buffer lists the tokens that are not characters (`non_chars`) and those with contents
  (`kept_codes`) without reading the text. Font names are interned.
- **Searching** reads the text one character at a time, and the clipboard and the undo history hold
  plain characters as text, not as tokens (`CopiedText`). Cut deletes without a list of the tokens
  that go (`delete_range_quietly`), Paste of text with simple codes puts it into the document one
  token at a time (`insert_copied_from`), Undo and Redo do the same, and a gap buffer whose hole has
  become larger than half its text gives the room back. Peak RSS without a limit, 200 pages: Cut
  35.9 MiB (was 66.6), Paste 37.7 MiB (was 87.5); after the Cut the program holds 25.9 MiB. The
  document itself takes 31.0 MiB when opened, so neither fits into 24 MiB of resident memory.
- **Saving** needs only the page count and the places of tabs and page breaks (`SaveLayout`), so no
  page is laid out again for it. One look at the codes tells which kinds a document has
  (`CodeKinds`); a pass that could find nothing is left out, and the others read the codes only.
  If nothing is to be replaced or added, the text goes into the file as bytes straight from the
  buffer (`TokenBuffer::encode_text`), otherwise through `PatchedTokens` as before. Tests compare
  with a save in which every pass runs (`encode_wpd_with(.., true)`).
  The file is no longer read and compared before a save (see below).
- **A file that somebody else uses** (live WP 8.1, 2027-01-01). wordexact does the same since the owner
  decided it that day (`wp-gui/src/file_lock.rs`):

  | Case | WP 8.1 |
  |---|---|
  | Another program gives the open file a later time, or replaces what is in it | Save writes over it without a question |
  | The file is opened again, in a second window or by a second WP | That window has `(Read Only)` in its title, and Save opens Save As |
  | A macro saves another document over a file that is open | Refused, and Save As opens |

  Not tried: what WP does with a read-only window after the first one is closed. There wordexact asks for a
  name, and accepts the old one. A macro's `FileSave` ends with an error here instead of opening Save As.
  The lock is `flock` on Linux and macOS and one byte far behind the end of the file on Windows, so other
  programs can still read and write the file. It is not WP's own lock: wordexact and WP do not see each other's.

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

Added in the second round:

| Test | Compares |
|---|---|
| `paged_layout_equals_full_layout_after_edits` (as above) | now also every exact page with a layout that keeps no lines (`PagedLayout::without_kept_lines`, `same_pages_as`): start, state, tokens read, text, size. `PAGED_PLAIN` switches the kept lines off for the whole run |
| `pages_behind_an_edit_get_their_lines_from_the_layout_before` (`tests/paged_layout.rs`) | 240 paragraphs, text typed at the top four times: caret, page count, every page, and that pages were made from kept lines |
| `kept_lines_give_way_to_what_stands_around_a_paragraph` (`tests/paged_layout.rs`) | 24 things between plain paragraphs (box, columns, table, footnote, endnote, header and footer, Widow/Orphan, Block Protect, conditional end of page, hyphenation, justification, line spacing, font size, bold, hanging indent, margins, hyperlink, page numbers, centered pages, hard page, tabs and long words, comment), 26 edits above each that move every paragraph through every place |
| `a_window_that_moves_its_rows_shows_the_frame_after_painting_what_it_is_told` (`wp-render`) | a window kept by moving rows and painting `RowsMoved::then` with the frame, with and without Reveal Codes, caret moved, text typed, caret blinking |
| `scripts/test_phase3_gui_xvfb.py`, step 5 | the screen after 16 scroll steps (wheel and arrow) with the program's own picture, with and without another window over the text: 0 pixels differ |
| `saving_leaves_out_only_passes_that_find_nothing` (`document.rs`) | the file with the file in which every pass runs, for the fixtures as they are and after edits that add each kind of code |
| `token_buffer::tests` | 4000 random edits against a list of tokens, the lists of codes, the bytes of the text, JSON |
| `freed_memory_goes_back_to_the_system` (`wp-gui`, glibc) | resident memory before and after |

Runs of the second round, all without a difference unless said: `paged_layout` with seeds 7 to 8
and 40 rounds, 31 to 33, 77 to 79 and 140 to 142 with 50 rounds on the WP 6 to 8 corpus, the
shipped files and the fixtures (143 documents, 21,450 checks and 2,540 pages made from kept lines
in the last run, which was on the final code); `paint_fuzz` with Corel's fonts, seeds 61 to 63,
311 to 313 and 520 to 522 with 60 rounds (372 runs each), and with the built-in widths, seeds 161
to 164, 411 to 414 and 620 to 623 with 120 rounds (72 runs each). The tests of `wp-core` and
`wp-render` pass on `i686-unknown-linux-gnu` (561 tests). On the final code also: the unedited
save (`test_lossless_roundtrip.py`, 148 of 148 files unchanged), the nine offline suites
(`diff_phase*.py --wp-cli-only`), and the five window suites under Xvfb.

**One run differs, and did before this round:** `fb5f0ed416f1_421232.wp` (WP 6 to 8 corpus) with
`PAGED_FIRST_SEED=32 PAGED_ROUNDS=50`, round 39, after a hard page break was put between WP's own
marks (`0xE2`) near token 19356: `PagedLayout` has one page more than the full layout (a page of
one line that starts at token 19336). It happens with `PAGED_PLAIN` and in the code before this
round (`fcd51d2`) as well, so it is not the kept lines. Not repaired.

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
reads the saved file back. `--gate` exits with 1 if a step is slower by more than 10 % or 100 ms, whichever is more (5 ms for one character),
text is lost or the program is killed. It needs the reference files and Docker, so it does not
run in CI.

- One trial of 15 in the first round ended before a window appeared. 100 starts of `wp-gui` with
  the 40-page document under 0.10 CPU and 24 MiB, on a machine busy with other work, all drew
  their window (2027-01-01), so the program is not known to fail. What the benchmark did wrong:
  it started the program 0.7 s after the X server without asking whether the server listened,
  and a program that cannot open the display ends at once. It now waits for the server's socket.
  That this was the cause of the one trial is a guess.
- `--tag` goes into the names of the containers, for machines where several runs share Docker.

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
