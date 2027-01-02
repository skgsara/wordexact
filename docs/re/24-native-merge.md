# 24. Merge codes, automatic dates, labels and subdivided pages

wordexact used to store merge commands as its own `0xDB 0x90`-`0x9B`, which WP shows as
`[Unknown]`, and had no form for the rest. This file gives WP 8.1's own codes, all taken from bytes
that WP wrote (macros run in the live program, Corel's shipped files), and how wordexact uses them.
All numbers are little endian; lengths are in WPU (1200 to the inch).

## Merge codes: `0xDE`

Used 1,783 times in 89 of the 148 WP 6-8 files that were scanned.

| Bytes | Meaning |
| --- | --- |
| `DE sub 0A 00 00 00 00 0A 00 DE` | A command without parameters (`sub` `0x00`-`0x21`) |
| `DE 0D 0C 00 00 00 00 n16 0C 00 DE` | `ENDRECORD`; `n16` is the number of `ENDFIELD`s in the record plus one, 0 after `FIELDNAMES` |
| `DE sub 0A 00 01 00 00 0A 00 DE` | Start of a command with parameters (`sub` even, from `0x30`) |
| `DE sub+1 0E 00 01 00 00 pos32 0E 00 DE` | Its end; `pos32` is the offset of the start code in the document area |

The parameters are ordinary text and codes between the two codes, so commands nest. WP works out
`pos32` and `n16` again when it saves; old values do no harm. If a command is inserted while merge
codes are hidden, both codes have flags `03`, the end code has no position, and the parameters stand
between the bytes `8D` and `8E`.

Commands without parameters, from `0x00`: BEEP, BREAK, CANCELOFF, CANCELON, CONTINUE, DATE, DEFAULT,
DISPLAYSTOP, ELSE, ENDSWITCH, ENDFIELD, ENDFOR, ENDIF, ENDRECORD, ENDWHILE, NEXT, NEXTRECORD,
PAGEOFF, PAGEON, PRINT, QUIT, PROCESSON, RETURN, RETURNCANCEL, RETURNERROR, REWRITE, STEPOFF, STEPON,
STOP, PROCESSOFF, FEPOFF, FEPON, REPEATROW, REPEATROW.

Pairs, from `0x30` in steps of two: ASSIGN, CALL, CAPS, SWITCH, CASEOF, CHAINMACRO, CHAINDATA,
CHAINFORM, CHAR, CODES, COMMENT, CTON, DOCUMENT, EMBEDMACRO, FIELD, FIELDNAMES, FIRSTCAP, FORNEXT,
FOREACH, GETSTRING, GO, IF, IFBLANK, IFEXISTS, IFNOTBLANK, INSERT, KEYBOARD, LABEL, ASSIGNLOCAL, LOOK,
MRGCMND, NESTDATA, NESTFORM, NESTMACRO, NTOC, ONCANCEL, ONERROR, PROMPT, STATUSPROMPT, STRLEN, STRPOS,
SUBSTDATA, SUBSTFORM, SUBSTR, SYSTEM, TOLOWER, TOUPPER, VARIABLE, WAIT, WHILE, POSTNET.

WP inserts a hard return after `ENDFIELD`, a hard page after `ENDRECORD`, and writes `FIELDNAMES(a;b)`,
`ENDRECORD` and a hard page together. `Document::insert_merge_command` does the same.

**Display.** The document window shows `NAME(`parameters`)` with the name and brackets in red and
the parameters as they are; a command without parameters is `NAME` and a space. The codes print the
same way. Reveal Codes calls them `MRG: NAME`, with a pointed end on the chip of each half of a pair
(`MRGCMND` is `MRG: MRGCOMMAND`). Byte 7 of the document settings packet (type `0x02`) says how they
show: `02` as text, `06` as red markers (a star with four points), `00` not at all. In the last two
the parameters do not show either.

**Line ends.** A line can end before the name of a command, after its opening bracket, before its
closing bracket and after it. Measured with `scripts/wp_line_probe.py` (2026-12-31, right margin 9000, `FIELDNAMES(`
1336 wide): after text that ends at 8334 the whole `FIELDNAMES(ab)` starts the next line; after text to
7473 the line ends after the opening bracket; with parameters that reach 8967 or 8978, also ones with a
space in them, the next line holds the closing bracket alone, or the bracket and the `x` typed after it.
When the bracket still fits and the text after it does not (`FIELD(abcdefgh)` to 8959, then `, tail`),
the line ends after the bracket and the next one starts with the comma.
In the data file `tests/fixtures/phase9_m4_data.wpd` WP ends the first line after `Balance` and marks
the place with `BC`. WP's window shows that file on 5 pages, as wordexact does.

**File type.** Packet `0x56` (2 bytes): 1 form file, 2 data in a table, 4 data as text. Packet `0x59`
names the associated file. Without `0x56` WP does not show its merge bar. The first merge code that
wordexact inserts makes a document a form or a data file (index flags `08`, use count 1). A merged document
has neither packet.

**Line ends at merge codes** (WP's print of the shipped forms, 2027-01-02). A line can end in front of the text of a
code and behind it. Behind it only if the next word fits on a line of its own; the word goes on to the next space,
with the texts of further codes in it. A longer one (`Name;Name)VARIABLE(Name)`) fills the line and is divided
between two letters.

**Not merge codes.** `0xDB 0x00` is Counter Increase. `0xDB 0x01`-`0x09` raise the numbers WP keeps
itself: box, page, secondary page, chapter, volume, paragraph, footnote, endnote and line number
(`Box Num Inc`, `Pg Num Inc` and so on in Reveal Codes); `0xDC 0x01`-`0x09` lower them. Earlier
versions of wordexact read `0xDB 0x01` and `0x02` as ends of fields and records. That was wrong. No
file seen uses any of the 18. They have names now. The page,
secondary page, chapter and volume numbers follow them (see
[07](07-multipage-headers-pagenum.md)); the others do not change.

### What a merge does

`crates/wp-core/src/merge_engine.rs` follows the results of about 60 small merges in the live program.

- A form ends at `ENDFIELD`, `ENDRECORD`, `STOP` or `CONTINUE`, and so does the merge. `QUIT` copies
  the rest of the form as it is and ends.
- Field names ignore case. A number is the place of the field. An unknown field is empty.
- A line with only empty fields is left out, except the first line of a page (an option in WP).
- `IF` and `WHILE` take numbers, `"text"="text"`, `=` `!=` `<` `>` `&` `|` `!` and arithmetic.
  Text without quotes is not a value: the test fails.
- `IFBLANK(x)` and `IFNOTBLANK(x)` take a field name.
- Records end with a hard page, unless `PAGEOFF`. `NEXTRECORD` after the last record ends the merge.
- `NESTDATA` is in force until the form ends. After `SUBSTDATA` the form goes on with the first record of
  the other file, which replaces the data file. After `CHAINDATA` the records of the other file follow
  those of the data file. A form that runs either for every record never ends in WP; wordexact stops it.
- `MRGCMND` puts its parameters into the result as they are, codes included, without running them.
- `LOOK` leaves its variable empty when no key is pressed.
- `PRINT` prints the text made so far and takes it out of the result. So does the window of wordexact, after
  asking; without a printer the text stays and the report says so ([note 40](40-tools-menu.md)).
- `ONERROR` and `ONCANCEL` have no effect in a merge without errors. With the name of a label that does not
  exist WP stops the merge with an error.
- A label form or subdivision at the start of a form is written once, not for every record.

Supported: ASSIGN, ASSIGNLOCAL, BREAK, CALL, CAPS, CASEOF, CHAINDATA, CHAINFORM, CHAR, CODES, COMMENT, CTON, DATE,
DEFAULT, DOCUMENT, FIELD, FIRSTCAP, FOREACH, FORNEXT, GETSTRING, GO, the four IFs, INSERT, KEYBOARD,
LABEL, LOOK, MRGCMND, NESTDATA, NESTFORM, NEXT, NEXTRECORD, NTOC, PAGEOFF, PAGEON, POSTNET, QUIT, the three RETURNs,
STOP, STRLEN, STRPOS, SUBSTDATA, SUBSTFORM, SUBSTR, SWITCH, TOLOWER, TOUPPER, VARIABLE, WHILE.

PRINT, CHAINMACRO, EMBEDMACRO and NESTMACRO depend on who merges: the window asks the person first, `wp-cli`
plays macros only when told where they are, and otherwise the report has a warning. SYSTEM is in note 40. Files named by a form are only looked for in the folder of the form.
Work, output and depth are limited, so a form that never ends stops with a warning.

**The commands about the screen, the keys and the speed of a merge (live WP 8.1, 2027-01-01).** For
each, the form `A FIELD(Name) ` command ` B FIELD(Tier) end` was merged with a data file of two
records by `MergeRun (FormFile!; ..; DataFile!; ..; ToNewDoc!)` in WP and by wordexact, and the two
results were compared code for code:

| Command | WP 8.1 | wordexact |
|---|---|---|
| BEEP, CANCELOFF, CANCELON, DISPLAYSTOP, PROCESSON, PROCESSOFF, REWRITE, STEPOFF, FEPOFF, FEPON | the text as without the command | equal; warning "is skipped" |
| ONCANCEL(x), ONERROR(x), PROMPT(Say), STATUSPROMPT(Say), WAIT(5) | the text as without the command | equal; warning |
| STEPON, STEPON with a STEPOFF later | WP waits for a key after every letter it writes; with the space bar pressed until the end (third round) the same text and codes as without the command | equal; warning |
| REPEATROW | see below | built |

**REPEATROW.** A form `Top`, then a table with a header row, a row `FIELD(Name)` | `FIELD(Tier)REPEATROW`
and, in a second run, a last row `last` | `row`. WP's result is one document without a page break:
`Top`, one table with the header row, one row for each record (`Alice` | `Gold`, `Bob` | `Std`) and
the last row. The same form without REPEATROW gives the whole form once for each record with a
hard page between, as before. wordexact now writes the form once and the row that holds REPEATROW
once for each record (`repeated_row` in `merge_engine.rs`); both results equal WP's code for code,
and WP opens and saves wordexact's result with all rows. Outside a table row (in
plain text, in front of a table, behind one) the command does nothing in WP: every record gets the
whole form on a page of its own. wordexact does the same and says so in a warning.

The second review merged three more forms with three records. REPEATROW in the first cell of a
table of one row, and a form with a header row, the repeated row and a last row that holds
`FIELD(Who)` (WP fills it from the last record), equal WP's result code for code. REPEATROW in
two rows, in two tables, or twice in one row: the first one uses all records, and the text up to
the row of the second still has the last record. The row of the second comes once, and from there on
only the first field of the data file has a value, that of the last record; the others are empty.
(With the command twice in one row this begins behind the row.) wordexact does this since the
third round. Nine forms with three records were merged in both programs, seven with REPEATROW and
two with STEPON; all nine results are equal code for code.

Five more forms in the review: three are equal (REPEATROW beside a condition; in a table and before it; fields
behind the table). Two are not, both with a field behind the command: with REPEATROW in front of the
fields of its row (`{REPEATROW}{Tier}`, `{Name}`), `{Note}` in the next row is empty in WP and has the
value of the last record here; with the command in three rows, `{Tier}` behind the second command
still has its value in WP and is empty here.

**The rule behind this (live, 2027-01-02).** After WP has looked for another record and found none, the last record
is still there, with one exception: the field that is last in the data file is empty if it is the first one the
form asks for from then on and was not asked for before in this record. So it makes no difference in which row the
field stands. `PastEnd` in `merge_engine.rs` does this. 30 of 30 forms of four rounds (REPEATROW in one, two and
three rows, before and behind fields, twice in a row, with conditions, with one to three records) equal WP's code for
code, the two forms above among them. The sentence about "only the first field" above describes one case of it.

**SYSTEM in tables (live, 2027-01-02).** `SYSTEM(row)`, `(column)` and `(cell)` give the place in the table of the
result, `SYSTEM(line)` the line with its decimals, as `1.0`, and `(footnote)` and `(endnote)` the number of the last
note. Four forms equal. `line` needs a layout, which `MergeHost::lay_out` makes; the window and the macros use rough
widths for it.

**Empty lines (live, 2027-01-02).** A line whose field is empty goes. If the last field of the line is one that the data file does not
have, the line stays. Nine forms equal.

**EMBEDMACRO** fails in WP 8.1 for Linux itself: it reports that the macro it has just written to its temporary
directory does not exist. wordexact plays the macro. **STEPON** waits for a key after every step in WP; a merge here
runs without showing its steps, so the command is passed over with a warning.

**Envelopes in macros.** `MergeEnvelope (On!)` with the text between `MergeEnvelopeDefinitionBegin` and `...End` gives one
envelope for each record, behind all letters, each on a page of its own. 2 of 2 forms equal. The codes that
the dialog Envelopes... writes for the size of the paper were not compared.

**Checked:** Corel's `form.ltr` merged with its address data file gives 8 records whose 187 lines of
text equal WP's own merge. Before this change wordexact found 3 records and filled no field. WP in turn
merges a form and a data file made by wordexact and fills every field.

In tables (checked in the live program): lines with only empty fields stay in a cell. WP stops
responding when a field puts a table into a cell; wordexact inserts the text of that table, as when
pasting.

### Editing

Seen in the live program with `Alpha FIELD(Name) beta`:

- Backspace or Delete at the name or the closing bracket removes both codes; the parameters stay.
- Deleting a block with only one of the two codes keeps both and deletes the text. Text typed next
  goes where the block started.
- A copied block with only the start is completed: `ha FIELD(Na)`. With only the end it has no code.
- An automatic date is one unit: it is deleted and copied whole.

### Old files

`crates/wp-core/src/wpd/legacy.rs` turns `0xDB 0x90`-`0x9B` into the codes above on loading, so the
next save has the native form. Conditions such as `Tier=Gold` become `"FIELD(Tier)"="Gold"`.

## Dates: `0xD4 0x20`, `0x21`, `0x22`

`D4 20 .. 83 01 pid16 00 00 DD 0A` starts an automatic date, then comes the text shown last, then
`D4 21 .. 03 00 00`. WP replaces the text when it opens the document. wordexact does this when the
desktop program opens a document (the file changes only when it is saved) and in `wp-cli json` on
`refresh_dates`; plain loading never changes the text.
Reveal Codes shows the pair and its text as one `[Date]` code.

`D4 22` sets the format for the dates after it: the new and the old format, each `55 53` (the language, `US`) and
UTF-16 text ended by 0. Characters `0xFAnn` stand for a part of the date:

| `nn` | Part |
| --- | --- |
| `00`-`03` | weekday: full, 3 letters, both in capitals |
| `04`-`07` | day: plain, `01`, padded with a space, Roman |
| `08`-`0B` | month name, as the weekday |
| `0C`-`0F` | month number, as the day |
| `10`, `11` | year in full, Roman |
| `12`-`15` | year in two digits, as the day |
| `17`-`19` | hour 1-12 |
| `1A`-`1C` | hour 0-23 |
| `1D`-`1F` | hour 0-11 |
| `20`-`22`, `23`-`25` | minute, second |
| `26`-`29` | am, AM, a, A |

Without a format code dates are `FA08 20 FA04 2C 20 FA10`, "December 30, 2026". WP crashed on `FA16`
and on codes from `FA2A`: these are never written, and are left out when read.

## Labels: `0xD1 0x12`

The nondeletable part is a label form of 100 bytes:

| Offset | Field |
| --- | --- |
| 0, 2 | width and height of the sheet |
| 4, 5 | columns, rows (one byte each) |
| 6, 8 | width and height of a label |
| 10, 12 | left and top of the first label |
| 14, 16 | space between columns and between rows |
| 18-25 | left, right, top and bottom margin in a label |
| 26 | name, UTF-16, ended by 0 |

After it come the form that was in force before (100 bytes, only the margins of the page if there was
none) and 4 bytes, `00 00 00 00` for the first form and `01 00 01 00` when a form is replaced or ended.
A form with sheet width, columns and rows 0 ends the labels; its margins are those that come back.

Every label is a page of its own. They fill the sheet from left to right, then down. A label form
without a left margin still leaves about 0.1 inch free on the left; the reason is not known. The
document window shows the sheet in grey (`#C8C8C8`) and in white only the labels that exist.

## Subdivided pages: `0xD1 0x14`

`D1 14 10 00 00 02 00 cols rows oldcols oldrows was_on 00 10 00 D1`. The page is cut into equal
parts, each a page with the margins of the document. 1 by 1 ends it. WP then fills the old sheet with
`0xD0 0x1C` codes (`THPg`), also when it opens a file without them.

Places left empty when labels or a subdivision end count as pages: after 5 parts of 2 by 2 pages the next
page is 9. WP also prints page numbers, headers and footers on the empty places; wordexact does not.

WP's label files (`.lab`, product type `01 44`) have an index at `0x200` like that of a document. Type `02`
packets are a u16 for the kind of printer (1 or 2) and a form of 100 bytes as above. The Labels dialog and
the json commands `list_label_file` and `insert_labels` read them. wordexact brings seven Avery forms.

In both cases `PageLayout::sheet` holds the place on the sheet. The document window draws the pages
of a sheet together and PostScript/PDF export prints them on one page (`crates/wp-core/src/sheet.rs`).

## Columns

The type of column is the first byte of `0xD2 0x02`: 0 newspaper, 1 balanced, 2 parallel, 3 parallel
with block protect. `0xD2 0x03` is no column type but **Col Border**: with a border packet (type
`0x44`) WP draws lines between the columns. The packet is
that of boxes (see [23](23-native-graphics.md)) with a fifth edge, bit `10`: the line between columns.
wordexact draws that line with its thickness, colors and parallel lines, but not dashed. Borders with
outer edges ("Column All" and all box styles) show in WP half the column spacing outside the outer
columns, and its window then shows no line between them.

The code stands in front of the one that defines the columns. Measured in live WP 8.1 with seven documents
(borders Single, Double, Thick, Column All and Column Between, a fill, 2 and 3 columns, spaces of 300 to 1200 WPU): the top line begins
where the columns would begin, 33 WPU stand between it and the text, and 33 WPU are left under the last line of text,
beside the bottom line. A fill alone takes no room and ends at the margins. wordexact draws it so, within a pixel.

## What remains

- After a loop whose start is past its end, WP leaves another value in the variable than wordexact.
- Dashes of column borders, and a border whose code stands within the columns: only its line between them is drawn.
- A border around columns that go on on the next page was not compared; wordexact closes it on every page.
- Draft and Two-Page view show each label as a page.
