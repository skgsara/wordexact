# Native tables

How WP 8.1 stores and prints tables. Everything here was read from files and PostScript that WP 8.1
wrote for tables made with its own macros, and checked against the shipped templates and the
corpus. Implementation: `native_table.rs` (codes and packets), `native_formula.rs` (formula
tokens), `table_edit.rs` (changes to the grid), `macro_tables.rs`, `wpd/legacy_tables.rs`. Tests:
`crates/wp-core/tests/native_tables.rs`. All measures are WPU (1/1200 inch).

## Codes in the text

| Code | Meaning |
|---|---|
| `D4 2A` | Table definition starts |
| `D4 2C` | One column |
| `D4 2B` | Definition ends |
| `D0 0B`..`10` | Row: starts a row and its first cell |
| `D0 0A` | Cell |
| `D0 11`.. | Table off |
| `D4 44` / `D4 45` | Floating cell on / off |

**One-byte form.** A cell, row or table-off code without attributes may be one byte,
`0xD0 - subgroup`: `C6` cell, `C5` row, `BF` table off. They are kept as one byte until they get an
attribute.

**Undo text.** Between `F1 00` and `F1 01` WP keeps deleted text for Undo. Inside a table this
includes whole old column definitions, rows and cells. They are not part of the table.

### Table definition `D4 2A`

Prefix IDs: `[0x66 number, 0x44 border, 0x42 default line, 0x61 name, 0x43 table fill]`; 0 = not set.
Fixed data (18 bytes):

| Offset | Content |
|---|---|
| 0 | bit 0: own colour for the default line |
| 1 | position: 0 left, 1 right, 2 centre, 3 full, 4 absolute |
| 2 | u16 distance from the left edge of the page, for position 4 |
| 4 | colour (RGB, shade) of the default line |
| 8 | `02` |
| 17 | bits for what has been edited |

The number of columns is the first byte of the *deletable* data.

wordexact used to write the column count at offset 1. Such files showed tables of 1 to 4 columns
right-aligned, centred, full or at 0. They are repaired on load. They are recognised by the 18-byte
definition with position = column count and a first row with the bare inner block that only
wordexact wrote; `buscard2.wpt` shows that three columns with position 3 also occur in WP's files.

### Column `D4 2C` (17 bytes)

`[0]` bit 0 fixed width; `[1..3]` width; `[3..5]`, `[5..7]` left and right margin; `[7..11]`
attributes; `[11]` justification, distance bit, decimal digits (high nibble); `[12..14]` distance
of the decimal point; `[14..17]` number type.

### Row and Cell

The code describes the cell that *follows*. Prefix IDs: `[top, left, bottom, right, fill]`, trailing
ones omitted. The fixed data starts with a block with a u16 size and `20` at its end. That block
describes the *preceding* cell (its place on the page, formula, value) and WP writes it anew when it
formats the page. WP 6 files have size 0. WP always gives the first row a
place, so wordexact writes one too.

After it come attribute blocks, each between two equal bytes. Total lengths include both:

| Byte | Length | Content |
|---|---|---|
| `80` | 5 | row flags, u16 height. `01` single line, `02` fixed height, `04` header row, `08` may divide across pages; `10` occurs, meaning unknown |
| `81` | u16 | formula tokens, or a literal number |
| `82` / `83` | 4 | top / bottom margin of the row (default 100 / 48) |
| `84` | 9 | cell flags, justification, vertical alignment, u32 attributes |
| `85` | 4 | columns (`80` = covered from above), rows |
| `86` | 10 | fill: background colour and shade, foreground colour and shade |
| `87` | 6 | line colour |
| `88` | 6 | number type |
| `89` | 11 | value, f64 |
| `8B` | 3 | sides without a line: `01` left, `02` right, `04` top, `08` bottom, `10` no fill |
| `8C` | 4 | error number |

Cell flags in `84`: `01` own attributes, `02` own justification, `40` ignored in calculations, `80`
locked. Justification: 0 left, 1 full, 2 centre, 3 right, 4 full on all lines, 5 decimal. Vertical:
0 top, 1 bottom, 2 centre.

**Number type** `b0 b1 b2`: `b0` = decimals (low nibble), `10` commas, `20` round, `40` parentheses,
`80` CR/DR. `b1` low nibble: 0 General, 1 Integer, 2 Fixed, 3 Percent, 4 Currency, 5 Accounting,
6 Commas, 7 Scientific, 8 Date, 9 Text. `b2`: `80` align the currency sign, low bits the currency.

WP calculates with the stored number, not with the text of a cell. Real files hold many cells whose
text looks like a number but stores none; they are left alone until the cell is edited.

### Packets

`0x42` line style, `0x43` fill, `0x44` border, `0x61` table name, `0x60` floating cell name, `0x67`
floating cell number type. Names are in capitals; WP does not find others,
although formulas may refer to them in any case. Built-in lines: 0 single (16), -1 double, -2 dashed, -3 dotted,
-4 thick (80), -5 extra thick (160), -6 thin/thick, -7 thick/thin, -8 and -9 button.

### Names in formulas

A formula names a cell of another table, or a floating cell, by token `0A`, the length in bytes
and the name in UTF-16. Live WP 8.1 (2026-12-31): a file with a 2 x 2 table (WP's name for it:
`TABLE A`, packet `0x61`) was opened and a macro ran `FloatingCellCreate ()`,
`FloatingCellFormula ("Table A.A1+Table A.B2")`, `TableCalculateAll ()`. WP showed 5 and stored

`D4 44` .. number type `00 00 00`, error `00 00`, flags `03`, the value 5.0 as a double, token
length `2F 00`, then `0A 14 00` `TABLE A.A1`, `01`, `0A 14 00` `TABLE A.B2`

so the name is stored **in capitals and with the space of the table's name**, whichever way it
was typed (`TABLE A.A1` gave the same bytes). Behind the non-deletable data WP has `06 00 07 00`
and six zero bytes: the numbers of the packets of the table in front of the cell (number type and
name); they are there for a formula without any name too.

wordexact wrote `TABLE_A.A1`, its own way of writing the name as one word, into the file. WP's
`TableCalculateAll` then showed "??". Changing only the two underscores of that file to spaces
made WP show $5.00, so the name was the whole fault; the packet numbers behind are not needed.
Now a name is written in capitals with spaces for `_`, and read back with `_` for the spaces.
A formula may be typed as `TABLE_A.A1`, `Table A.A1` or `Floating Cell A`
(`native_formula::join_names`). Checked both ways: WP calculates $5.00 in a wordexact file with
either spelling, and wordexact reads WP's file and calculates 5.

Not covered: a table whose own name holds an underscore cannot be told from one with a space.

## How WP draws a table

- Lines lie inside the box of the cell. The painted end of a line includes its thickness.
- Where two cells meet and both have the default line, only the lower or right cell draws it. The
  default bottom and right lines appear only at the edge of the table or page.
- A border packet replaces the default lines on the outside.
- A fixed row height is exact; text that does not fit is clipped.
- Every flagged header row above the page break repeats on the next page.

## Changing the grid

| Action | Result in WP |
|---|---|
| Insert column | The column of the cursor is halved; the new one copies its column code and cell look. Joined cells across the place grow. |
| Delete column | Other columns keep their width; joined cells shrink. |
| Insert row | Copies the row format and look. Joined cells across the place grow. |
| Delete row | Joined cells shrink. If their first row goes, the next row takes over, without the text. |
| Join | Cells of one row are joined without separator, rows with a hard return. |
| Split column / row | The width is divided; the cells of other rows (or columns) span the new parts. |

WP writes height 0 for a row inserted next to one with a fixed height; wordexact copies the height.

## Tables inside tables

WP 8.1 has none. Checked live by copying a 3 x 2 table: pasted into a cell it becomes text, with a tab
for every cell and a hard return for every row after the first; pasted anywhere else it stays a table.
With the cursor in a table, the toolbar's table button is disabled. wordexact does the same, and
`TableCreate` does nothing there. Files that hold nested tables are still shown and kept.

## Calculating

Measured with formulas typed into live WP: text counts as 0 in arithmetic, `-2^2` = 4, `2^3^2` = 512,
`PMT(rate, present value, periods, future value [, type])`, likewise `PV(rate, payment, periods,
future value)` and `FV(rate, present value, payment, periods)`. Without a type the result is never
negative; with one, also 0, it has the sign opposite to the amounts. A formula that uses something wordexact
does not know keeps the result it has.

Powers, `EXP`, `LN` and `LOG` are calculated with additions, multiplications and divisions only
(`portable_math.rs`), so that stored results do not depend on the platform's maths library. The same goes
for `SIN`, `COS`, `TAN` and `ATAN`.

A cell marked "ignore when calculating" adds nothing to a sum (measured with `SUM`).

## Functions

Measured on 2027-01-01 and 02 with one formula in each row of a table, the same table calculated in both programs.
All functions of WP's list are there (`formula_eval.rs`). Of 487 formulas 471 give the same text. The other 16:
date, time and random values of another day or another run; `RATE` and `IRR` where no rate fits; `CONCAT` and
`LENGTH` of a cell with an error; a number with 17 digits; `EXP(1000)`.

**Number types.** Two bytes of flags in a cell, column or table: byte 0 has the digits in bits 0 to 3, `10`
commas, `20` rounding for calculation, `40` negative numbers in parentheses, `80` with CR and DR; byte 1 has `20` for the
currency sign, and a third byte `80` for its alignment beside the number of the currency.

**Review (2027-01-02, 425 formulas of its own).** 181 of the first 192 gave WP's text, then the rules behind the rest were read
and built: a value of `VAR` and `STDEV` with one number is empty; `PRODUCT()` is 0; an empty part in `IF` is an error;
`MID` with a number below 0 leaves so many letters at the end out; the month may be 13 but not more; numbers from
1e22 on are written as `1.00000000000e+22`; halves go up (`12345678901.25` is `12345678901.3`); `CHAR` from 1 to 31 gives the
pictures of the IBM PC; `MEDIAN` and `TRUNC` are no functions of WP. Left different: `--5` is -5 in WP, `HOUR` of a number
below 0, dates from the year 4000 on. A text of a formula ends at 30,000 letters here, so that a few cells cannot fill the memory.

**Typed numbers (live).** When the cursor leaves a cell, a number in it gets the form of the cell: `7` becomes `7.00`, `$7.00`
or `7.00%`. For per cent `0.256` is 0.26 %. A `%` is a number only in cells for per cent, a `$` only in those for currency and
accounting. General and Text leave everything alone. wordexact does the same with the keys, with a click and in macros
(`finish_typed_number`). WP also reads `5 apples` as five o'clock and `+3` as 300 %; that is not copied.

`TableQuickSum` writes `SUM` of the cells above up to the first that is no number; a copied formula moves its
references; text in columns with tabs becomes a table with one column for each tab (`TabularColumn!`).

## wordexact's old private codes

`DB 82`..`DB 86` (cell style, formula, header row, floating cell) are converted to the codes above
when a file is loaded. They are no longer written.

## Not known or not done

- Rotated cells and skewed rows: no sample was found in the templates or corpus and no probe was
  made. Blocks `8A`, `8D`..`8F` and row flag `10` are kept, not interpreted.
- Formula token `44`, date values, currencies other than the dollar are kept but not formatted.
- RTF and HTML conversion does not carry the attributes of cells.
- `jobapp` and `planday` print on 2 pages instead of 1. Their text wraps because the condensed
  Humanist 521 font is replaced by a wider one; the tables themselves match.
- `scripts/compare_real_files.py` still reports `qcashflw` and `expense` as 1 page against 2. Its
  number for WP is taken with the merge prompts visible; WP prints both on 1 page.
- WP stores a fill chosen by macro as a packet; wordexact writes the equivalent `86` block.
