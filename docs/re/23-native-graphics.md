# 23. Native graphics boxes and lines (`0xDF`)

WP 6-8 stores graphics boxes and lines in function `DF`. Earlier versions of wordexact used an
invented code (`DB 80`), which WP 8.1 shows as unknown. This page describes WP's form. It was
established from files made by live WP 8.1 (dialogs and macros), from single-byte changes to them,
from WP's converter `cvt`, and from corpus and shipped files. Statements that were not proved are
marked.

Code: `native_graphics.rs` (codes and packets), `layout/boxes.rs` (placing), `wpg2.rs` (pictures),
`wp5_import/graphics.rs` (WP 5.x), `macro_graphics.rs` (macros).

## Result

| Check | Before | After |
| --- | --- | --- |
| Native files (49): box and line codes laid out | 0 | 242 of 242 |
| Shipped files (99): the same | 0 | 79 of 79 |
| WP 5.x files: graphics codes that `cvt` writes and we do not | 366 | 0 |
| WP 5.x boxes with all fields as in the output of `cvt` | 0 of 339 | 327 of 339 |
| Files with WP's page count: native / shipped / legacy | 29 / 90 / 165 | 33 / 90 / 162 |
| Text equal: native / shipped / legacy | 49 / 99 / 281 | 49 / 99 / 281 |

Counts are for the main text, without the codes that WP keeps only for Undo (`F1 00`..`F1 01`; 4 in
native and 23 in shipped files). Laid out does not mean at the same place: of 346 boxes and lines
whose place WP stores in the file, 175 are within 40-60 WPU of it and 44 more have only the right
size. Most of the others stand in text that breaks differently.

In live WP 8.1, eight files written by wordexact (all box kinds, five picture formats, converted old
files, macro output, three imported WP 5.x files) opened, took typing in four places and were saved,
without an unknown code, a hang or lost text.

## The code

    DF sub size(2) 80 nPID pid(2).. ndSize(2) nd.. [deletable data] size(2) sub DF

`sub` is 0 for a character box, 1 paragraph, 2 page, 3 graphics line. Unknown data stays in place.

### Boxes

The first PID is the box style (packet `41`). The rest follow in the order of the flag bits.

| nd | Meaning |
| --- | --- |
| 0 | sequence number (u16), then 12 zero bytes |
| 14 | size of what follows (u16), then the same less 4 (u16) |
| 18 | override flags (u16), then one section (u16 size, data) for each set bit, high to low |

Each section starts with its own flag word, again with fields from the high bit down.

| Bit | Section | Fields |
| --- | --- | --- |
| 8000 | counter | PID, packet `11` |
| 4000 | position | `4000` general (mask, data): bits 0-2 anchor, 08 page offset, 10 overlap; `2000` horizontal: flags, i16 offset, first and last column; `1000` vertical: flags, i16 offset; `0800` width and `0400` height: 0 fixed or 1 automatic, u16 |
| 2000 | content | `4000` type: 0 empty, 1 text, 2 linked, 3 picture, 4 equation; `2000` rendering, see below; `1000` alignment (mask, data) |
| 1000 | caption | `8000` PID, packet `08`; `4000` side and offset; `2000` width |
| 0800 | border | `8000` PID, packet `44`; `4000` edges, see below; `1000` inside and `0800` outside space, 4 x u16 |
| 0400 | fill | `8000` PID, packet `43`; `4000` colors: `0A 00 00 80`, then R G B shade twice |
| 0200 | wrap | `4000` (mask, data) |
| 0100 | hypertext | kept, not used |

Horizontal flags: bits 0-1 from the page edge, margins or columns; bits 2-3 left, right, center,
full. Vertical flags are alike; for a character box, bits 2-3 select top, bottom, center or
baseline.

The vertical offset of a character box does nothing (live probe, 2027-01-02: equations and text boxes, each alignment
with offsets 0, 119 and -200; boxes of WP 5.x files have such offsets, `c9c4`).
A box of the style Equation (-4) without spacing of its own has 100 inside on all four sides; those from WP 5.x, whose
spacing is given, have the 100 only at the left and the right.
WP 8.1 prints a character box without space around it, also where its border data gives outside space.
A character box that begins a line stands beside the other boxes there, as text does.

Rendering begins with `8000` (mask, data), which tells what PIDs there are. Pictures: packet `40`,
which refers to the data packet `6F`; `4000` native size, `2000` flags, `1000` scale (16.16),
`0800` shift. Text: packet `08`; `4000` quarter turns in bits 2-3. Equations: `03 03`, packet `08`
with the source and packet `64`.

**Border edges.** Section `4000` of a border is a block with its own flags. In it `8000` (mask, data)
has bits for left, right, top and bottom. Set in both: the edge takes the next PID of the code, a
line style (`42`). Set only in the mask: no line at this edge.

**Equation packet `64`.** WP keeps the laid out formula here. If boxes have none, WP shows the last
formula of the document in all of them. `cvt` writes one packet for each equation with only
`01 00 0A 00 00 00 00 00 00 00`, and WP fills it; wordexact does the same. What a filled packet holds,
and how wordexact uses it: [note 38](38-graphics.md), section 8.

### Style packets

Packets `42`, `43` and `44` have a name field: a flag word, then an i16 which is zero or negative
for one of WP's own styles, or else the length in bytes of the UTF-16 name that follows. WP finds
styles by name: when the length was missing, every box took the fill of the last one.

### Graphics lines

PIDs: line style, and its companion packet. nd is 14 zero bytes, `10 00`, and

| At | Meaning |
| --- | --- |
| 16 | bit 0 vertical, bit 1 the stored thickness is used |
| 17 | horizontal flags, i16 position, column |
| 21 | vertical flags (low bits 2: on the baseline of the text line), i16 position |
| 24 | thickness, length, space before, space after (u16 each) |
| 32 | `05 00`, then 1 if the stored color is used, 0 for that of the style; R G B shade; 2 bytes |

A text line that holds only a line on its baseline is as high as that line and its spacing. Text
runs through a line at a set position: tested with six lines of different size and place.

### WPG 2 pictures

WP 8.1 draws no bitmap, and fills shapes in black, unless the start record is followed by the class
3 record `39` with `06 03 00 00 01`. Brush colors in class 3 records are not used for filling. New
pictures (PNG, BMP, TIFF, JPEG, EPS) are converted to WPG 2; the original file is not kept.
The third byte of a record is the number of records of class 3 after it that belong to it, so it is
1 for the start record, which only `0x39` follows. With the number of objects there, WP 8.1 took the
drawing for attributes and showed an empty box (barcode, charts, drawings) or left out the first
objects. The count of such files is corrected when they are opened.
Record `19` (ellipse or arc) ends with a word whose low bit is 1 if a closed arc is closed with a chord
and 0 if it is a wedge. The arc runs counterclockwise from its first to its second point.

## WP 5.x

`DA 00`..`DA 04` are boxes (figure, table, text, user, equation), `DA 05` and `DA 06` horizontal and
vertical lines. The options for each kind are in `D2 05`..`D2 09`: 62 old and 62 new bytes with the
caption side (0), gray shade in percent (1), line kinds (2: top, bottom; 3: left, right; four bits
each), outside space (6) and inside space (14). Pictures are in the prefix. `cvt` turns the first
options of a kind into its box style; wordexact writes them as overrides in each box.

Many legal forms draw the vertical rulings of their paper as horizontal lines 12 WPU long and 13200
thick, in a header.

The page counts of 26 files changed; 12 are closer to WP, 1 is as far and 13 are further away:

- `448901`, `190550`: imported equations were 5 to 15 % higher than in WP; now laid out with WP's sizes, see below.
- `229988`, `339576`: the boxes have WP's size (and in `229988` its place), but the text around them
  had too many pages already.
- `294919`, `181520`: the boxes have WP's size, but stand elsewhere because the text before them breaks
  differently.
- `011118`, `119250`, `513105`, `483912`, `186698`, `285797`: a line in the header of every page changes
  the room for text. That row is as low as in live WP, so older errors no longer cancel out. This was
  traced for `119250` and `513105` and is assumed for the others.
- `824431`: lines in a header and 12 paragraph boxes; not traced further.

## Boxes beside each other

Measured in 88 documents with two or three paragraph boxes, all placed alike by wordexact now:

- A box is aligned, with its offset, within the first room from the left that the boxes before it
  leave in its column over its whole height. A box wider than the room, whatever its alignment, and a
  box of full width get the width of the room.
- An offset can take it out of the room only where the room ends at the margin of the text: to the left as
  far as the printer reaches (348 from the edge of the paper, 360 in WP's print of these documents), to
  the right by at least 700. It never takes it to another box.
- A centered box stands 1 further right than half the difference (width 500 in a room from 2320 to 9000: 5411).
  So does a centered box with nothing beside it.
- Space around the boxes before it counts, that around the box itself does not.
- The space above a paragraph box keeps text away like the box itself, from the top of the paragraph
  down: a box lowered by 330 with 120 around it takes the first line of 224 beside it, one lowered by
  350 does not.
- If the first room is narrower than about 160 WPU (150 is too narrow, 170 is not), or there is none, the
  box goes down by whole lines of text until there is room, also if there is room further right.
- A box with text on one side only takes the other side as well; one with text on neither side takes
  all of it. Boxes over or behind the text are moved too, but take no room themselves.
- A box at a fixed distance from the edge of the page is not moved.
- Text that finds no room also goes down by whole lines.
- The space at the right of a box that was made narrower ends with the room: the text right of it starts where
  the room ends (at 2080 for a room from 1200 to 2080).

These rules were measured again on 2027-01-01 in WP's print of 360 pages with two boxes (six first boxes; the
second 500, 1500, 3200 or 6000 wide, three alignments, offsets of 0, -300, -900, -2000 and 700). The sides of
all boxes and the text beside them are WP's, up to the 12 WPU between 348 and 360. An earlier reading, that a
box wider than its room reaches into the margin with its full width, was made from the text only and was wrong.

## Text beside boxes

Measured on 2027-01-01 with 70 documents of wordexact (one or two text boxes 1000 or 1500 high at the
left, in the middle or at the right, paragraph and page anchored, a long paragraph beside them), read
back from the copy WP 8.1 saves after laying them out; `crates/wp-core/tests/native_graphics.rs`.

- A row of text beside boxes has one room between each pair of neighbours. WP fills every room of the
  row from the left and then goes down one line. Each room is a line of its own in the file, ended by a
  soft return. Three rooms (two page boxes) are filled the same way.
- A room is used if it is at least two average letters of the font wide: 166 WPU in 12 point Times
  (165 is left empty), 332 to 334 at 24 point, 83 or 84 at 6 point, between 169 and 200 in 12 point
  Arial, between 201 and 250 in 12 point Courier. The average letter is the one that letter spacing
  uses ([note 27](27-line-breaking.md), section 1). The same limit holds when the room is the only
  one of the row (a box that leaves 164 at its left and nothing at its right: the text goes below).
- A hard return ends the row: the next paragraph begins in the first room of the next row.
- A row is as high as its highest line (24 point text in the second room: the next row is 424 lower).
- Centered, right-aligned and justified text is set within its room. Tab stops keep their places on the
  page; a tab with no stop left in its room goes to the next room. An indent holds in every room it
  reaches into.
- A word that does not fit the rest of a room goes to the next room. If that one is narrower than the
  word, the word is cut where the room ends and goes on in the following room (`alp` + `ha`), also when
  the following room would hold it whole.
- With text allowed on the larger side only, or on one side only, the other rooms of the box stay empty.
- The caret goes down from a row to the next row, not to the next room (WP's line walk stops once a
  row).

What WP writes for a row (`E2 00` in front of each line: a flag byte, then the room twice as left and
right edge; the second pair has the indent in it):

| Flag | Meaning |
|---|---|
| `04` | a room with text; another room of the row follows |
| `00` | the last room of the row, or the full width again |
| `05` | a room too narrow for text; WP ends it with `B0`, or begins the next line with `B3` |
| `01` | a room 1 WPU wide where a box stands at the margin |

`BC` stands where a word was cut at the end of a room. wordexact does not write these codes; WP adds
them when it lays the file out.

- A word wider than the room is cut where the room ends, in table cells, headers and notes as on a page.
  Text that stands before the code on the same line, such as the number of a note, moves beside the box.
  Checked 2027-01-01 against WP's print of 16 documents (boxes 2500 to 7200 wide, rooms of 600 to 1700).
  Where the box code begins the paragraph, all lines on the page, in cells and in headers are equal (six
  documents). Two habits of WP are not imitated: in a footnote, and in every place when text stands before
  the code, the lines *below* the box keep the ends they have without the box.

### Tables beside a box

Measured with 10 documents (a paragraph box 2000 wide at the left, in the middle or at the right and a
table of three columns after it in the same or the next paragraph; WP's line walk and its saved copy):

- The table and its rows start where they would without the box; the box does not move the table.
- Each line of a cell stands in the room the box leaves inside the text area of the cell, by the rules
  above (a box from 1200 to 3200 and a first column from 1300 to 3700: the text starts at 3320; long
  text has five lines of `a a` there and then the full width of the cell).
- If the box leaves no room in a cell (80 WPU on either side of it), the text of the cell begins on the
  first line below the box, and the row grows by those lines (five lines of 224: the second row starts at
  2692 instead of 1572).
- With text allowed on neither side the table starts below the box.

wordexact does this for tables in the text of the page. Cells carried over from the page before, and
tables in columns, headers and other boxes, are laid out without regard to the boxes of the page.

Not measured: which baseline the lines of a row with different fonts share (wordexact gives each
line its own), and rows inside table cells, headers and notes, where wordexact uses the same rule
but cuts no words.

## Boxes near the end of a page

Measured in live WP 8.1 with boxes 3600 high after 35, 41 and 45 lines of text:

- A paragraph box that would reach below the text moves up until its foot is at the bottom margin,
  also above its own paragraph. The text there then runs beside it. The box goes to the next page
  only if the line with its code does.
  Not understood yet: with a few lines left WP moves the line of the code and its box to the next page also where the
  line still has room beside the box that moved up. With 48 lines to a page and a box 2000 high this was so for
  `abc`, code after 47 lines; for a full line, `abc`, code after 45; for a full line, code after 46; for two full lines, code after 44
  and 45. It was not so for a code that begins its paragraph, and not for a full line, code after 45. wordexact keeps the box.
- Empty lines before a hard page or the end of the text stay on the page of the box, over it, when
  there is no room below it, but not over a box as high as the text (see below). When text follows, the
  lines go below the box or to the next page.
- When a box begins its line and still fits on the page, but the line finds no room below it, the box
  stays and the text or return after it starts the next page (21 documents with two boxes, the second
  4500 to 5300 high after one of 5000). If the box does not fit either, both go to the next page.

## Page boxes and the text before their code

Measured on 2027-01-01 with ten lines of text, a page box at the left and a paragraph after it (copy
saved by WP): the box stands on the page of its code, and the lines before the code give way like
those after it (box at the top: the first lines run beside it; box of full width or with text on
neither side: all ten lines go below it; box 1500 below the top margin: the lines from the one that
reaches it on run beside it). A box 9000 high, which leaves no room for the ten lines, goes to the
next page with everything after its code. wordexact does the same since 2027-01-02, but on pages with
columns ([note 27](27-line-breaking.md), section 4).

## Size of text boxes

Nine boxes printed by live WP (2027-01-02): an empty line behind the last return of the text counts in an automatic
height. An automatic width is no more than the text needs, but a box without text keeps its width.

## Graphics at a set place in a header

Five documents printed by live WP (2027-01-02). A box or line at a set height on the paper stands there on the page
on which the header is set, but a box not above the top margin of that page. On later pages with another top margin
it moves with the margin, also beyond the edge of the paper. A line as thick as the page is high (WP 5.x files draw
the rules beside numbered lines so: 12 long and 13,200 thick) is cut to 360 from the top and the bottom edge. wordexact
drew such a line as wide as it is thick, a black page; that is repaired. A vertical line in a header that is as high
as the page ends where the room of the text does, above the footers (prints of four files, 3,300 lines), and a box
in a header is cut there too (`698f`, 290 pages).

## Page boxes larger than the text

Seven documents printed by live WP (2027-01-02). A box that counts from the margins of the page is no wider and no
higher than the area of the text: one of 9840 by 13,400 becomes 7800 by 10,800. Moved down it stays 360 above the
edge of the paper. An empty line behind a box that leaves no room makes a page of its own, also in front of a hard
page; a hard page right behind the code does not. (Before, wordexact kept such lines over the box.)

## Captions

Above or below its box, on the outside, a caption stands 22 WPU away from it, and the box takes that room
too: text wraps around box, gap and caption (measured with boxes of 970 to 1390 WPU in WP's PostScript).

## Boxes in watermarks

Measured in live WP 8.1 (on screen) with a picture and a text box in a watermark:

- A watermark is black and starts at the top margin. Its shade comes from `D4 19` and its place in
  the middle of the page from `D1 04`, both of which the Watermark macro of WP writes.
- Center Page moves the boxes with the text. The free space is counted from the foot of the lowest box.
- `D4 19` shades neither pictures nor the text in text boxes.
- Text of the page runs over all of it, and is not moved by the boxes.

wordexact drew all watermarks centered in 25 % gray before. New ones get both codes, so they look as
before, now also in WP. Watermarks that older versions wrote without the codes appear as WP shows them.

## Copying

Boxes copied to another document take their picture, text, caption and style packets with them. Boxes
copied within a document share them, except for the caption, which holds the number of the box. Captions
are numbered again when a box is inserted, pasted, cut or restored.

## Reveal Codes

WP shows `[Box]` and `[Graph Line]` for all kinds. Only with the cursor on the code does it show
more, such as `Box (Char Anc.): Edit Num 4;Button`. wordexact always shows the short form.

### What WP adds behind a box: `E2 00` and `B0`

When WP 8.1 saves a wordexact file with a box that leaves no room for text beside it, it writes
behind the box code a row of pairs `E2 00` + `B0` and then one more `E2 00`, in front of the
Hard Return. For a chart 2100 WPU high with a caption there are 12 pairs, for a text box 780 WPU
high 5, for a picture with text beside it none (only the last `E2 00`).

| Code | Non-deletable data | Read as |
|---|---|---|
| `E2 00` in each pair | `01`, then `B0 04`, `B1 04`, `B0 04`, `B1 04` (1200, 1201, twice) | this line has no room for text: it runs from 1200 to 1201 WPU |
| `B0` | none (single byte) | end of a line that WP leaves empty beside the box |
| last `E2 00` | `00`, then 1200, 9000, 1200, 9000 | the full width between the margins again |

The numbers are what WP wrote; the reading of them is an inference from the counts and the box
heights. WP's Reveal Codes shows `[Box (Para Anc.): Edit Num 1;Figure: image.wpg][HRt]` and
nothing for these codes, so wordexact hides them too (they stay in the file). They used to show
as `[Var:E200]` and `[0xB0]`. `E2 00` is also the code found 352 times in 9 files of the corpus.

## Old files of wordexact

Codes `DB 80` become `DF` when a file is opened. A box whose picture cannot be decoded keeps the old
code. `tests/fixtures/phase9_m3_old_boxes.wpd` is such a file.

## Open

- Fill patterns 19 to 24, 26, 30 and 31 are pictures (bricks on a slope, fish scale, honeycomb, small clouds,
  wire fence, weave, balls, waves, round stones). WP's are artwork and are not copied: wordexact draws its own by
  rules, with the same repeat of 16 pixels (`fill.rs`, `picture_dot`). Seen beside WP's at 100%; they are not equal
  and not meant to be. Gradients and patterns in tables and paragraph borders are not read.
- A box as high as the page with text in the same paragraph: wordexact puts the text below the margin.
- The print of boxes, captions, dashes, shapes and equations was compared with WP's PostScript
  ([note 38](38-graphics.md)); pictures were compared on the screen only.
- WP shows a text box with a fixed height of 700 WPU with its second row cut off; wordexact shows
  both rows.
- Boxes with linked content (type 2) and hypertext on boxes are kept but have no function.
- Text in pictures is drawn in Helve-WP; only its size, color and boldness are followed.
- WP crowds the letters of small text in a picture that is dark gray instead of black; charts
  therefore write all their text in black.

## Gradients and patterns

A fill packet (`0x43`) has in its second section `00`, foreground (R G B shade), background
(R G B shade), a kind and the length of the data that follows. Worked out by changing one byte
at a time of the fill in a shipped template and looking at live WP 8.1:

| Kind | Data |
| --- | --- |
| 0 | `00 n`: pattern `n`, 1 to 31; 0 and above 31 are plain foreground |
| 1 | shape (0 linear, 1 radial, 2 rectangular), steps u16 (0 smooth), angle in degrees with the fraction in the first word (2 × u16), center from the left and from the top (u16, 65535 is 100 %) |

- The foreground color is at the center and the background color at the farthest edge, on each side
  for itself. Radial gradients reach the background at the farthest corner.
- Positive angles turn counterclockwise. `n` steps are drawn as `n + 1` bands.
- Patterns are drawn with one dot for a screen pixel at 100 %. The numbers: 1-3 are 50, 25 and 12 % dots, 4-5 grids, 6-7 diagonal grids, 8-9 horizontal, 10-11
  vertical, 12-15 diagonal lines, 16-17 checks, 18 bricks, 25 plaid, 27 squares, 28 crosses, 29
  triangles. wordexact draws these from rules in `crates/wp-core/src/fill.rs`.
- Only the shipped templates use gradients ("Gradient 1" and "Gradient 2"). Printed to PostScript,
  "Gradient 1" becomes plain black, while the screen shows it from white at the top to black;
  wordexact prints what the screen shows.

## Pictures of OLE objects

The picture of an OLE object is a WPG 2.0 packet with a capsule: record `21` (flags, two corners) and
one or two records `12` (a zero word, then the data). The data is WPG 2.0 records or a Windows
metafile, with or without the placeable header. When both are there, the WPG version is used.

Five metafiles are in the native files of the corpus, four of them without a WPG version. WP 8.1 for
Linux leaves the box of these four empty, on the screen and in PostScript, and so does wordexact since
2027-01-01 (decision of the owner). The metafile stays in the file when it is saved. Metafiles can be
inserted from disk (`wmf.rs`); clipping, raster operations and turned text are not followed.

## Sizes in equations

First measurements; the complete rules, from 1041 formulas, are in `crates/wp-core/src/equation/` and
[note 38](38-graphics.md), which wins where the two differ.

Measured in WP's PostScript, in WPU for 12-point type (an em of 200). An equation has the initial
font of the document (12 points), not the font where it stands. Scripts have 2/3 of the size, scripts
of scripts 1/2.

- Margins 22. A line of text reaches 154 above and 43 below the baseline (110 and 25 in a script, 88
  and 16 below that). Nothing is put between neighbours. `+ - = <=` are 120 wide, `<` and `TIMES` 113.
- Fraction: 16 from the numerator to the bar, 42 from the top of the bar to the denominator, the bar
  44 above the baseline; 16 free on both sides, and the bar 24 and 8 longer than its contents.
- Superscript: bottom 44 above the baseline, or 119 below the top of something higher than a line;
  32 to the right after a letter. Subscript: top 51 above the baseline, or 94 above the bottom.
  With both: 11 between them.
- `SUM`: 165 above and 55 below the baseline, 220 wide and 55 after it. `INT`: 198, 132, 125. Limits
  stand 11 above and below, centered, also at `INT FROM TO`; those of `INT SUB SUP` stand beside it.
- `SQRT`: sign 111 wide, 11 higher than its contents, and 38 free above.
- `STACK`: 11 between rows; `MATRIX`: 110 between rows, 132 between columns. Their middle is 55 above
  the baseline.
- `LEFT` `RIGHT`: one piece up to one line of text, else 418 + n * 66 high, standing on the bottom of
  the contents. 43 and 51 wide, large round ones 111 and 119.
- `BAR`, `HAT`, `VEC`, `DOT` are written after their letter and do not change its height; `OVERLINE`
  and `UNDERLINE` are written before and add 33.
- Function names in capitals (`LIM`) are variables.

## Moving and resizing with the mouse

Measured by dragging boxes in WP 8.1. The alignment stays: only the offset grows by the distance
(a box at the right margin gets a negative one), and resizing writes a fixed width and height. Both
set the overlap bit `10` of the general flags. wordexact does the same, by changing only the parts
of the code that differ (`native_graphics::change_box`). A paragraph box dragged above its paragraph
goes to the paragraph there, and a character box to the place in the text; what WP does in these two
cases was not looked at.

