# Commands of the Format menu: codes, layout and dialogs (Phase 14)

What live WP 8.1 writes, prints and shows for the commands below, and what wordexact does. All of it
was read on 2027-01-01 from files WP saved after a macro or its own dialog, from the PostScript
WP printed for them, and from captures of its window. Bytes are in hexadecimal; words are little
endian. Lengths are WP units (WPU), 1200 to the inch.

A code is `group sub size flags [count ids] size data old group`: "ids" are numbers of prefix packets,
"data" cannot be deleted, "old" holds the values that were in force before.

## Line numbering

`D3 12` `[Ln Num: On]`, `[Ln Num: Off]`. One id: the font of the numbers, or 0. Data, 25 bytes:

| Byte | Meaning |
|---|---|
| 0-1 | a check value that WP works out again |
| 4 | flags: 01 on, 02 restart on each page, 04 count blank lines, 08 all newspaper columns, 80 from the margin |
| 5-6 | position, WPU |
| 7-8, 9 | first number printed, interval |
| 10 | 1 when the numbers have a font of their own; then 12-13 size, 14-17 attributes (one bit each), 18-20 colour, 21 shade |

`D8 09` `01 00 n n` sets the number, `D9 09` `00 method` the method, `DB 09` and `DC 09` go up and down.

- The right end of a number stands at margin minus position (from the margin) or edge plus position.
  No number starts left of the printer's edge (360 WPU, 0.3"); in later columns not left of the middle of
  the gap between the columns.
- It stands on the baseline of its line, in the document's initial font.
- `n` is printed when `n >= first` and `(n - first)` is a multiple of the interval. A new page starts
  with the last number that was set. Switching numbering on does too.
- A table row has one number, at the first line of its first cell. Headers, footers, footnotes and endnotes
  have none. An empty last line of the document has one, also when the endnotes start on it.
- After Z come AA, BB, CC. That holds for page numbers as well; wordexact had AA, AB.
- Indents do not move a number, the left margin adjustment of a paragraph does.

Measured: 458 numbers in 41 documents. What still differs comes from fonts that are not in the free
set and from lines right after text below 2.6 points.

## Drop caps

`D3 17` `[Dropcap Definition]`. Ids: font, border, fill. Data, 30 bytes: 0 number of letters (0: the
first word), 1-2 attributes and 3-4 which of them count, 9-11 colour, 12 shade, 15 height in lines,
19 lines the text is moved down, 23-24 part in the margin (`FF FF` is all), 25 flags: 04 allow for
diacritic, 08 no wrap, 10 allow for descender, 40 use the colour.

- The letters are as large as makes the capitals of the regular face `ascent + (N - 1) * line` high.
- With a border or fill they have a tenth of that height on each side between line and letters (at the
  left and right rounded to 4 WPU), and a fifth of the size of the text between the frame and the text.
  Checked for 1 to 5 and 8 lines at 12 and 24 points with three kinds of frame: the largest difference is 5 WPU.
- In the margin: that part of the width of the first letter with its frame, however many letters there are.
  Only for one letter at 100 percent the space to the text counts too. Nothing stands left of 360 WPU;
  the text then begins further right.
- "Allow for Descender" makes the frame higher by the depth of the letters and 56 WPU, not the letters smaller.
- The N lines stay together on a page. Drop caps work in cells, columns and headers.

The menu command makes one at once (three lines, one letter). WP then shows a property bar with six
buttons. wordexact opens one dialog with the same settings when the paragraph has a drop cap already.

The heights of capitals of Roman-WP (0.660 of the size) and Helve-WP (0.720) are measured in WP's output. Other
faces use those of the free replacement faces. "Allow for Diacritic" is up to 8 WPU off.

## Borders and fills of paragraphs and pages

`D3 0F` and `D1 10` have the same form: ids border and fill; data 14 zero bytes, the size of the changes,
and the changes to the styles, then what WP's formatter notes. The changes: flags `80 00` border,
`40 00` fill (in the high byte), then for the border `06 00 00 02 r g b shade`, for the fill
`0A 00 00 80`, foreground and background with a shade each.

- The space between line and text is 33 WPU on the top and the sides; at the bottom the 33 WPU are
  below the line. A fill without a border has none. Styles with exact spacing use their own.
- Table cells, columns, headers, footers and notes have the same frames. A border that is switched on in a cell
  goes on in the cells behind it and below the table. A frame ends above a table or columns and starts again in
  each column and behind them. Where a border is switched on right before a table, WP leaves the room for the
  top of a frame above the table and draws nothing there.
- Each paragraph in a frame has its own margins: the sides move with them, without a line between.
- The shadow of Shadow and Heavy Shadow is 90 WPU wide and takes that room below the paragraph.
- Column All and Column Between draw a line between the paragraphs.
- The first line of a style stored by name is the innermost.
- A page border stands at three quarters of each margin and holds for the whole page, also when the
  code comes later on it. WP writes the code at the start of the page. Its fill covers the whole frame.
  No line stands nearer to the edge of the paper than 360 WPU.
- For a page that begins at a soft page break WP writes a Delay code at the hard page before it. wordexact
  writes the code itself at the start of the page.
- WP leaves the code of an earlier border of the page in the file, in front of the new one. wordexact takes
  it away, with the Delay code that ended it.
- "Apply border to current page only" adds a Delay code for the next page that holds `D1 10` without ids.
- WP shows and prints nothing for the four gradient fills in paragraphs and pages. wordexact does the same.

Names and bytes of all 30 border styles, 31 fill styles and 32 line styles are in `border_styles.rs` and
`line_styles.rs`; unit tests compare several with the bytes from WP. In the list of line styles "Thick
Single" is number -10 and "Extra Thick Single" is -4, the line of the border style "Thick".

Not done: Customize Style, round corners (kept in the file, drawn square), column borders in this dialog.
Fills that are not one colour are painted with the first line of text they belong to, so a frame in a table row that
is divided between pages has its pattern on the first page only.
WP strokes dashed and dotted lines; wordexact draws them as small rectangles with its own pattern.

## Hidden text

`D4 42` `01 00 00` begins it and `D4 43` ends it. When it is not shown, WP sets bit 2 of the flags and
puts `8D` and `8E` around the text. Bit 1 of byte 14 of packet 02 says that it is not shown. Text that is not
shown takes no room and is not printed; a hidden hard return joins the two lines. Notes in it are neither
printed nor counted: the note behind it gets their number. The Hidden box of the
Font dialog makes it, View > Hidden Text shows it.

## Typesetting

- **Overstrike** (`D4 29`, [note 32](32-format-menu-codes.md)) is now also drawn in cells, headers and
  notes. To the cursor and delete keys it is one letter, also with Reveal Codes closed (6 macros in live WP).
- **Printer Command**: `D4 15` data `01 00`, old `01` for text or `00` for a file name; packet 24 holds the text as
  bytes or the name in 16 bit characters. WP's PostScript has the bytes as they are, with `<27>` turned
  into character 27, in front of the next letter. wordexact's PostScript does the same for bytes below 128;
  a PDF leaves them out. A file is read only when PostScript is made, at most 1 MB, and only an ordinary one.
  Pause Printer is `D4 28` without data, `[Pause Ptr]` (macro `PrinterPause`).
- **Kerning** (`D4 16`) and **justification limits** (`D4 24`, two words in percent): WP 8.1 writes and
  names them, but they changed no position in its PostScript or window in the texts tried (two
  fonts, six settings of the limits). wordexact writes and shows them, and they do nothing either.
- **Leading** (`D3 07`, one signed word): added below every line before the line spacing multiplies it.
  The code goes to the start of the paragraph. The last line of a page, a column or a table cell does not
  need the room: its leading may reach into the margin, the notes or nothing.
- **Baseline Placement** (bit 0 of byte 0 of packet 02): the first baseline of a page and of its header
  stands at the margin, so all of it moves up by the ascent of the first line.
- **Manual Kerning** writes an Advance to the right or left (`D4 04`).
- Set Pitch of Word/Letter Spacing is letters to the inch: 1200 divided by the width in WPU, where the width is the percentage of
  the font's average letter or space, rounded down. Read from WP's dialog with ITC Galliard 12 pt (82 and 67 WPU): 100 % is
  14.63 and 17.91, 130 % of the space 13.79, and 12 letters to the inch give 121 %. When both fields were used, WP stored the
  percentage worked out from the pitch, 129 for a typed 130; wordexact stores what was typed.

## Redline method

Packet 02, byte 0, bits 1-2: 0 printer dependent, 4 left margin, 6 alternating, 2 right margin; bytes 2-3
the character. The character stands 240 WPU outside of the margin on every line that has redlined text, in
the initial font, once for a table row and beside each column of its own; an empty line in redlined text has one as well; alternating puts it right on odd page numbers and left on
even ones. On paper the text is red only with "Printer Dependent" (WP's red is 1, .25, .25).

## Two-sided printing, default font, document style

- `D1 0F` edge and width is the binding offset `[Binding Width]`; `D1 13` `[Dbl-Sided Print]` is 1 for the
  long edge, 3 for the short, 0 for off. WP writes both at the start of the page. Its PostScript
  had no command for duplex printing, and neither has wordexact's. The print job asks the printer
  system for it when the Print dialog leaves it off.
- Default Font changes packet 25 (number of the font, size in 1/50 point).
- Current Document Style edits the codes of the `InitialStyle`. WP opens its style editor. wordexact's
  dialog has the margins, justification and line spacing, and keeps other codes.

## Footnotes and endnotes

| Code | Data | Meaning |
|---|---|---|
| `D1 07`, `D1 08` | word | space between footnotes, endnotes (200) |
| `D1 09`, `D1 0A` | word | amount to keep together (600) |
| `D1 0B`, `D1 0C` | 1 or 0 | restart on each page, (continued...) message |
| `D1 0D` | 1 or 0 | notes right below the text |
| `D1 0E` | above, below, place, width, position | separator line; id of the line style or 0 for none |
| `DB 07`, `DC 07`, `DB 08`, `DC 08` | 0 | number one up, one down |

- WP writes the `D1` codes at the start of the page. In the middle of a line they would end it.
- Of a note that goes on to the next page at least the lines wholly inside of the amount stand on the
  first, and one line in any case; else the line with its number moves. 91 of 91 cases matched
  (rooms of 200 to 1220 WPU, amounts of 0.2 to 1 inch, for both kinds).
- The area starts with space above, the line (as thick as its style says) and space below.
- With the message, `(continued...)` takes the last line, at the right margin, and the next page starts
  with the number and `(...continued)`.
- Notes below the text come after endnotes with one line of the text between.
- A number cannot go below 1: WP writes no code then.
- On a page with room for fewer than three lines of a note wordexact leaves out the messages; WP was not tried.
- `D0 1C` in an endnote is where WP began a new page when it saved. It is no line of the note.
- In `FootnoteOptions` WP's recorder writes `BottomOfPage!` for "Place Notes Below Text", and plays it so.
  wordexact records and reads the same. `FootnotePosition` has the names the right way round.

Not done: Edit Numbering Style (In Text, In Note).

## View and highlight

- **Graphics** off shows each box as an empty frame, with the room of its caption. It is not stored.
- **Table Gridlines** draws thin grey lines where the lines of the table are and leaves out its lines and
  fills. wordexact has no lines for cells without any.
- **Highlight > Print/Show** hides the colour in the window. It is not stored in the file. WP's PostScript had
  no highlight colour in any case; wordexact prints it while it is shown.
- **Guidelines** of WP has Table, Margins, Columns and Headers/Footers. wordexact has one box for margins
  with headers and footers.

## QuickFormat and Define Outline

QuickFormat takes the font, size, attributes and paragraph style at the cursor and gives them to each
block selected with the mouse, until Escape or the command again. WP's own files after QuickFormat (an attribute
pair; face, size and an attribute) show the same: codes in front of the block and behind it, the mode stays on.
WP writes the font as paired codes (`D4 1A` and `1B` with flags `87` and `86`), wordexact writes the new font in
front and the old one behind. Define Outline offers the seven definitions WP has by itself and Start New Outline;
Create, Edit and Options are missing.

Graphics Styles was not started: it edits the default styles of each box type, and the packets behind that
were not read.

## How it was checked

WP to wordexact: text rows and rectangles of our PostScript against WP's for the documents of each section;
rows within 4 WPU. wordexact to WP: documents from `wp-cli json` with these commands were opened in WP, which
named every code in Reveal Codes, and printed; their rows match but for the drop cap sizes above. The
families `format_menu` and `note_options` of `scripts/gate_phase11_unknown.py` repeat the first part. The
dialogs are driven by the checks `linenumbers`, `dropcap`, `pageborder`, `typesetting`, `notes`,
`document_settings`, `view_toggles`, `quickformat` and `outline` of `scripts/test_phase14_gui_xvfb.py`.

Real files: the PostScript of wordexact before and after this work was compared for files of the corpus and
of `reference/real_files` (the run was stopped before the end). The number of pages changed in two: one now has
WP's 5 (it had 6), the other 81 (it had 80, WP has 89). Rows at WP's place rose in
`f3e76282921f` from 185 to 370 of 538 and in `4a1db5730c85` from 2046 to 2092 of 2757; redline marks in `c4ad052906d7`
from 0 to 181 of 184. No file examined had fewer rows right than before.

## Review (2027-01-01)

The layout was checked again with documents that the work above had not used: 112 made by WP and 8 made by
wordexact, all printed by WP. What was wrong is corrected in the text above: frames of drop caps other than three
lines high, several letters in the margin, paragraph borders outside of the text of the page, notes in hidden text,
numbers beside endnotes, leading at the end of cells and pages. Now 1786 of 1797 rows of text stand where WP has
them (5 WPU). The others: a framed drop cap one line high whose letters are smaller than the text, a face that is
not in the free set, the x of an overstrike (read wrongly from WP's file), and parallel columns with a border and
1.5 line spacing, which [note 39](39-editing-selections.md), section 13, has corrected since.
`crates/wp-core/tests/format_layout.rs` and `format_damage.rs` keep the findings.
