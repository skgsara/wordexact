# Table and Column Pagination

How tables, rows and columns continue across pages, and the check that no text is laid out off the
paper. Everything marked *verified* was read from PostScript printed by the real WP 8.1 (`wprint`,
"Passthru PostScript") for the same `.wpd` files.

## 1. Cause of the lost text

`0xD0` table boundary codes change subgroup with the break that precedes them. The parser had two
of them swapped, so a table that ended at a page break never ended: the rest of the document became
one endless row that ran off the bottom of the page.

| Subgroup | Meaning | Before | Now |
| --- | --- | --- | --- |
| `0x0A` | Cell | cell | cell |
| `0x0B` | Row | row | row |
| `0x0C` / `0x0D` | Row at soft end of column / page | row | row |
| `0x0E` / `0x0F` | Row at hard end of column / and page | row / ignored | row |
| `0x10` | Row after a **hard page break** | table off | row, starts a new page |
| `0x11` | Table off | off | off |
| `0x12` / `0x13` | Table off at soft end of column / page | off / **row** | off |

Evidence: over the 49 filtered WP 6-8 corpus documents and 92 shipped templates there are 382 Table
Definitions; `0x11` + `0x12` + `0x13` occur 369 + 1 + 11 = 381 times, and each `0x13` directly
precedes the next Table Definition or the end of the document. `0x10` always occurs between rows of
one table (17 times). `0x0F` was not seen in the corpus; its meaning follows from the sequence.
That `0x10` starts a new page is *verified* with a synthetic table.

Two further defects in the same code:

- Rows deleted by the user stay in the file between Undo codes (`0xF1 0x00` .. `0xF1 0x01`). They
  were laid out as live rows. Eight corpus documents and templates contain such rows or cells.
- A row, a vertical span or a parallel column taller than the page was placed whole and ran off it.

## 2. Row information flags

After the `0x20` marker of a Row code, an optional `0x80 <flags> <height u16> 0x80` block holds the
row flags. Flag `0x08` is "divide row across pages" (*verified* by setting it on otherwise
identical files; corpus `000115` uses it).

## 3. Rules

Synthetic documents, 12 pt, 48 lines per page. "Same" means the same first and last line on every
page as the WP print.

| Case | WP 8.1 | wordexact |
| --- | --- | --- |
| Row fits a page but not the space left | moves down whole, flag `0x08` or not | same |
| Row taller than a page, flag on | starts in place; continues at the top of the next page without top padding; bottom padding is reserved on every page | same for the first cell |
| Row taller than a page, flag off | starts on a new page, then **the rest is dropped** | starts on the same page, then continues |
| Rows joined by a vertical span | move down together when they fit a page | same |
| Joined rows taller than a page | start on a new page, then the rest is dropped | same start, then continue |
| Parallel columns | run on to the next page | same |
| Parallel with block protect | moves down whole, then continues if taller than a page | same |
| Table in newspaper columns | rows continue in the next column, then the next page | same |

Deliberate differences:

- Where WP drops the text of an oversized row, wordexact continues it. Losing text is not worth
  matching.
- In a divided row with more than one cell, WP places the second cell on the last page used by the
  first cell. wordexact continues all cells side by side.
- A table inside *balanced* columns, or balanced columns that would run past the page, fill the
  columns in order. Page breaks match WP; the last page is not balanced.

### Footnotes and endnotes

Read from WP 8.1 prints of synthetic documents (one line after another, 12 pt):

- A note is split line by line. The line with the reference stays on its page if the first note that
  does not fit still gets at least two lines there (or all of them, if it is shorter). Otherwise
  that line moves to the next page.
- The rest of the note stands at the foot of the next page under a separator, before that page's
  own notes. When a page is full after one note, the later notes of the same line move on too.
- If continued notes fill the page, it holds no text.
- The same rule applies to a table row with a reference in one of its cells. Notes in cells, columns
  and body text share one numbering in document order.

Page breaks match WP line for line for one note of 12 to 150 lines at various heights, and for a
12-line note in rows 20, 24, 26 and 28 of a table. Known differences:

- WP puts the notes of newspaper columns below each column; wordexact puts them at the foot of the
  page over its full width.
- WP drops text when a cell or its note is taller than a page; wordexact continues it.
- The gap between notes and the gap before endnotes differ, which can move a break by one line when
  several short notes share a line.

## 4. Implementation

- `slice_region()` cuts laid-out cell or column content at a height that splits no line. Nested
  tables are cut at the same height.
- `TableResume` keeps the next row, whether that row was already started, and the consumed height
  of each unfinished cell. `LayoutState::parallel_resume` does the same for parallel columns.
- Every page places at least one line, so layout always ends.
- `LayoutState::footnote_carry` holds footnote lines for the next page; `pending_endnotes` keeps the
  lines of an endnote that are still to be placed.

## 5. Off-page check

`DocumentLayout::off_page_glyphs()` counts visible glyphs whose origin is outside the paper.
`export-ps`, `export-pdf` and the matching JSON commands report `off_page_glyphs` and `warnings`;
the first two also write the warning to standard error. `print` reports `warnings`. The GUI shows
the warning after an export or print. `ok` stays `true`, because the file was written.

## 6. Results

Corel Type 1 fonts, 49 corpus documents + 92 templates:

| | Before | After |
| --- | --- | --- |
| Glyphs below the page | 115,313 in 4 documents | 0 |
| Glyphs beyond the left or right edge | 255 in 5 documents | 137 in 2 documents |

| Document | Pages before | Pages after | WP 8.1 | Native words (4+ letters) missing, before -> after |
| --- | --- | --- | --- | --- |
| `436801` | 54 | 101 | 100 | 6,430 -> 35 of 15,389 |
| `285797` | 21 | 88 | 87 | 6,295 -> 531 of 8,380 |
| `498293` | 26 | 47 | 44 | 1,415 -> 94 of 3,782 |
| `000115` | 91 | 95 | 74 | not comparable (native font has no text mapping) |
| `417549` | 41 | 40 | 38 | not measured |

Most of the 531 words are run-together neighbours (`REPORTSCREEN` for `REPORT SCREEN`), not lost
text. The output of all 12 fixtures in `tests/fixtures/` is byte-identical before and after.

Regression tests: `crates/wp-core/tests/table_pagination.rs`, `crates/wp-core/tests/note_pagination.rs`.

## 7. Known gaps

- Page counts still differ from WP in 32 of the 116 documents with a native print, mostly
  templates. Causes seen elsewhere: fixed row heights (flag `0x02`), fonts and graphics.
- Header rows marked with row flag `0x04` are not repeated on following pages; only wordexact's own
  Table Pro header rows are.
- WP shares the height of a vertical span equally among its rows; wordexact adds the surplus to the
  last row.
- `191076` (134) and `660207` (3) still have glyphs beyond the side edges. They are now reported.
