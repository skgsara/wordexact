# Selections, typing and the View menu (Phase 14)

Seen in live WP 8.1 for Linux on 2027-01-01 (`xwp` in Docker against `Xvfb`, driven with `xdotool`; the
codes were read from the files WP saved). Parts that are edited on the page are in
[note 33](33-editing-parts.md).

## 1. Cells of a table

**How cells get selected**

- A selection that begins and ends in one cell is a run of text. As soon as its end is in another cell
  of the same table it is made of whole cells: the rectangle between the two. With Shift+Right, from
  `a|2`: first the `2`, then the cells a2 and b2, then a2 to c2, then a2 and a3 (the cursor is in a3, the
  selection spans the columns from the anchor to the cursor).
- When the end leaves the table, the selection is a run of text again. It covers the lines of the cells,
  not the cells.
- Near the upper side of a cell (7 rows of pixels at 100%) one click selects the cell, two its column,
  three the table. Near its left side one click selected the cell and two the row. The left side did not
  answer in every try; which places answer was not found. wordexact takes the 6 pixels along both sides.
- Selected cells are drawn in reverse video as whole cells, with white lines between them.
- Edit > Select > Table takes the table of the cursor.
- Save with a selection asks "Save selected text only?". wordexact does not ask.

**Delete** (also Backspace) empties a block of cells. The look of the cells stays and the cursor too. With
whole rows or columns selected the dialog *Delete* asks for Columns, Rows or Cell Contents (the one that
is not selected as a whole is grey), with the whole table the dialog *Delete Table*: Entire Table, Table
Contents, Table Structure (leave text), Convert to Merge Data File, the same with names from the first row.
"Leave text" puts a tab (`E0 11`) between the cells and a hard return between the rows; nothing follows the
last cell. Typing a letter empties the cells and puts the letter into the cell of the cursor.

**Cut and Copy** open *Table Cut/Copy*: Selection, Row, Column and, for one cell, Cell with To Cell, Down
and Right.

| Choice | Cut leaves | Paste in a table | Paste outside |
|---|---|---|---|
| Selection | empty cells | goes over the cells from the cursor's on; what reaches past the edge is dropped | a table of those cells |
| Row | the rows are gone | the rows stand above the row of the cursor | a table |
| Column | the columns are gone, the others keep their width | the columns stand to the left of the cursor's; those on the right shrink to what is left between the margins, down to 1 WPU | a table |
| Cell, Down *n* | | no paste: the *n* cells below get the cell at once | |

The look of a cell (code bytes `84`, fill, number type) goes with it. What *To Cell* does after OK was not
found: nothing changed, and Paste then did as after Selection. wordexact treats it as Selection. WP's
columns can shrink to 1 WPU, wordexact's to 12.

**Formatting.** Ctrl+B and Ctrl+E with cells selected write into the codes of the cells: `84 01 .. 10 00 ..`
for Bold, `84 02 02` for centred, and no codes into the text. The selection stays. A font size writes its
code and the code that takes it back into every cell. The same commands in a macro (`SelectTableRow ()`,
`AttributeAppearanceToggle (Bold!)`) are different: one pair of codes around the run from the first cell to
the last. wordexact does both.

## 2. Rectangle and Tabular Column

Both are grey until something is selected; they then change the selection.

- **Rectangle** keeps, of every line between the two ends, the letters whose middle lies between the two
  places across the page.
- **Tabular Column** takes whole columns between tabs. Cut leaves the tabs. Where the column of the last
  line is wider than that of another line, WP cuts the next column of the other line too (`twoo` and
  `three` with `hhhh` below). That is a fault of WP; its picture of the selection does not show it.
  wordexact cuts what it shows.
- **Cut and Delete** take the parts out; the cursor ends in the last line. Bold puts a pair of codes around
  each part.
- **Paste of a rectangle** puts the first row at the cursor and the others into the lines below, at the
  same place across the page. A line that is too short gets spaces in front; a line that is missing is
  added. An empty row leaves its line alone.
- **Paste of tabular columns** goes in front of the column the cursor is in. With the cursor at the end of a
  column that a tab follows it goes behind the next column, at the end of a line behind that line's last.
- After a paste the cursor stands in front of what was pasted.

Dragging the mouse from one word into another selects whole words, including the one it began in; the end
of a drag at the start of a word takes the space before it and not the word.

## 3. Where the selections are in the code

- `crates/wp-core/src/document/cell_block.rs`: blocks of cells. `selection.rs`: rectangle and columns.
  `macro_select.rs`: `SelectTable`, `SelectTableRow`, `SelectTableColumn`, `SelectCell...`,
  `SelectRectangle`, `SelectTabularColumn`, `TableCopy`, `TableMove`, `TableMoveModeEnd`,
  `TableDeleteBlock`, `TableDeleteTable`.
- `crates/wp-render/src/select.rs`: how a selection is drawn. Clicks, the cursor and the edges of a
  selection follow the pixel columns in which the letters are drawn, at every zoom.
- `crates/wp-gui/src/state/select.rs` and `edit_actions.rs`: the window and WP's dialogs.
- `wp-cli json`: `select_block`, `cut_block`, `paste_block`, `delete_block`, `delete_table`, `format_cells`.

## 4. A tab stop found on the way

In Courier 10 cpi, `dddd` followed by a tab: the text behind it stands at the stop 120 WPU (one space) after
the last letter. wordexact took a stop at exactly one space's distance for the stops of a tab set, but went
on to the next of the default stops. Both take it now.

## 5. Checked

- `crates/wp-core/tests/selections.rs`: the results above, as seen in WP.
- `scripts/test_editing_xvfb.py`: the same with mouse, keys and dialogs in the window, with Undo.
- `scripts/gate_phase11_unknown.py --only blocks`: live WP opens a file with cut, copied, pasted and formatted
  cells, rows, columns and a rectangle, shows no unknown code and saves all of them.

## 6. Guidelines and Table Gridlines

The dialog has the check boxes Table, Margins, Columns and Headers/Footers (all on at first) and Use as
Default. *Table* draws the sides of cells that have no line in the document in the gray of the margins, one
pixel wide; *Columns* draws a box around every column, from the top of the columns to where they end.
*Table Gridlines* draws the sides of all cells so and leaves out their own lines and fills. wordexact does
the same (`crates/wp-render/src/guides.rs`). The rows and columns of a table without lines and of two
newspaper columns were compared with a capture of WP of the same file. The sides of cells are `C8C8C8`, the margins and columns `CCCCCC`.
At the right and below the table they are the last pixels of its cells. Where a margin changes on the page the guide line steps with
it. With *Table Gridlines* WP leaves out the lower side of a cell that spans rows (one case); wordexact draws it.

## 7. Toolbars

WP lists 17 bars: Property Bar, Application Bar, WordPerfect 8, WordPerfect 7, WordPerfect 6, Font, Format,
Graphics, Hyperlink Tools, Legal, Macro Tools, Outline Tools, Page, Reference, Resume, Shipping Macros and
Tables. It shows at most ten at once ("The maximum number of toolbars ... has been reached"), each in a row of
its own between the menu and the property bar. The buttons of each were read from their QuickTips.

wordexact has the same list (`crates/wp-gui/src/toolbars.rs`), nine bars beside the usual one, and keeps the
choice in the preferences. Buttons whose command is missing are left out:

| Bar | Left out |
|---|---|
| WordPerfect 7, WordPerfect 6, Resume | section heading |
| Legal | pleading |
| Shipping Macros | paragraph break symbol, reverse text, filename stamp, check box: macros that are Corel's |
| Tables | line style of the selection |

The main bar has WP's buttons in WP's order, Draw Object and Web Page among them. Document Summary, headers and page
numbers are in the menus only, as in WP. QuickSum writes `SUM` over the numbers above the cell, or to its left if
there are none above.

Not WP's: a button without an icon of ours shows letters; the order of the rest is WP's.

## 8. Shadow Cursor

On at first. With the mouse over empty space between the margins a blue line stands where a click would
put the cursor, with an arrow to the side to which text will run: to the right from a tab stop, to both sides
in the middle, to the left at the right margin. It takes the nearest of the tab stops, the middle between
the margins and the right margin.

| Click | WP writes |
|---|---|
| below the text | a hard return for each line down to there; then |
| at a tab stop | a tab (`E0 11`) for each stop up to there |
| in the middle | `E0 40` |
| at the right margin | `E0 80` |
| behind the text of a line | the same, with indents (`E0 30`) instead of tabs, as its Tab key does there |
| below centred or right-aligned text | `D3 05` (Left) behind the first hard return, then as above; only the returns where the click is at the middle of centred text or the right margin of right-aligned text |
| less than about an inch behind the text | nothing; the cursor goes to the end of the text |

The distance in the last row was not measured closely (80 pixels: nothing, 110: three indents). wordexact
takes 1200 WPU. It shows no shadow cursor in lines that are not left-aligned and while a part is edited; what WP
does there was not looked at.

Seen in WP and done here (2027-01-02):

- In Draft view all of this works too, also below the last line.
- In a cell of a table the mark has no arrow: it stands at the end of the text of the cell, and a click puts the
  cursor there and writes nothing.
- In columns the edges, the tab stops and the middle are those of the column. Below the columns a click ends them
  (`D0 1A`, `D2 02` with one column) and writes the returns behind that, counted from the lowest line; then the
  edges of the page count.

## 9. Paste Special and Repeat Next Action

Paste Special has two choices, *WordPerfect formatted text* and *Unformatted Text Only*, with text on the
clipboard. The macro command `PasteSpecial` pastes at once, and has a third choice, `OnlyFunctions!`, which left nothing
behind from a text with bold letters.

Repeat Next Action holds for the next command, whether from a key, a menu or a button: Paste came eight
times, Ctrl+D wrote the date eight times, and Bold was switched eight times. A command with a dialog opens it
once.

## 10. QuickCorrect while typing

Tools > QuickCorrect has four pages: QuickCorrect (words and their replacements), QuickLinks, Format-As-You-Go and
SmartQuotes. Every choice is on at first, and End of Sentence Corrections is None. The keys were pressed in the
live program and the codes read from the file it saved.

| Typed | WP writes |
|---|---|
| `"a" 'b'` | `F0 20 04`, `F0 1F 04` and `F0 1D 04`, `F0 1C 04`; straight behind a digit |
| `a--b`, `c -- d`, `a --b`, `--"d`, `a---b` | `F0 21 04` (en dash), `F0 22 04` (em dash); not at the end of a word in front of a space (`x--- y`), and not for more hyphens |
| two spaces between words | one; two behind a sentence stay |
| a small letter at the start of a sentence | the capital, at once. A new paragraph begins a sentence only if the one before it ended one |
| `1st`, `11th` and a space | the two letters between `F2 05` and `F3 05`; not `2st` or `a1st` |
| `----` or `====` and Return | a horizontal line, `DF 03`, 16 WPU or double with 48 WPU, then the Hard Return |
| `*`, `o`, `-`, `>`, `+`, `^` and Tab at the start of a paragraph | a paragraph style "Quick" and the bullet: characters 6,34; 4,0; 4,50; 6,27; 5,72; 6,96 |
| `1.`, `1)`, `a.`, `a)`, `i.`, `i)` and Tab | a style "Quick 1." and so on, with a counter of one level named "1, 2, 3,", "a, b, c," or "i., ii., iii.,". A capital letter becomes a small one |
| another number than the next | `D8 00` sets the counter in front of the style |
| `www.x.org`, `http://..`, `ftp://..`, `mailto:..`, `a@b.c` and a space | a hypertext link; `mailto:` is added for the last |

The number of a list is a display code for the counter in the style's second On part, and the counter goes up in
its Off part. The Return key goes on with the style: its packet has the flags `1C`. With *New Bullet or Number on
ENTER* off in Insert > Bullets & Numbering they are `14`, and the next paragraph has no style. WP also ends the
style of a bullet with the flags `0C`, which wordexact writes for its own bullets. Return in an empty item moves it
down, Backspace takes the bullet away, and Tab at its start stands between the two pairs of start codes, in front
of the bullet. More tabs there become indents (`E0 30`) in front of the first. Return goes on with these tabs, and
Backspace takes the bullet and leaves them. A list that is begun behind a tab has the tab behind its start codes.

Shift+Ctrl+B writes a style with the same flags `1C`, so Return goes on with it too. wordexact does this for all its
bullets since 2027-01-01.

The characters of a style's name other than ASCII are WP's own, set and number, not Unicode.

**QuickLinks and exceptions (live, 2027-01-02).** The page QuickLinks has a list of words with addresses. `@` and such a word
become a link with the word as its text, without the `@`. An address behind an opening bracket stays text. Exceptions... on
the page Format-As-You-Go lists the words that end with a full stop but end no sentence. The list of a fresh WP was
measured by typing 474 abbreviations, each with a small word behind it: behind 113 of them no capital is made. `Mr.`,
`Mrs.`, `vol.` and `Inc.` are not among these, so `mr. smith` becomes `Mr. Smith` and `vol. ii` becomes `vol. Ii`.
wordexact does the same, as the owner has decided. Of 25 words with two capitals at the start (`WOrd`) WP keeps
`CDs`, `PCs`, `TVs` and `RVs`. Both lists can be edited here as there, and are kept in the preferences.

wordexact does all this (`crates/wp-core/src/as_you_go.rs`). Differences: a mark behind an address, a full stop too, stays
outside of the link, where WP makes it part of the address; no capital for the first letter when only dashes stand before it. It adds *Check Text*,
which corrects the whole document. Words that are added, changed or taken out of the list are kept in the preferences.

## 11. Words that are cut and pasted

Cut and Delete take the space beside a whole word along: `One two, three` without `two` is `One, three`. Paste puts
a space where a word would touch another one, on either side: `One` in `two` gives `tw One o`. Nothing is added
behind a full stop or a bracket. A mark such as a comma gets a space only behind it.

In Select mode a typed letter extends the selection to the next such letter and takes it in, Return to the next
Hard Return. Nothing happens if there is none.

## 12. Advance outside plain text, and past the foot of the page

30 small files were made with macros of the live program and printed by it. wordexact printed the same rows at the
same heights in 27.

- **In a header, footer or note** it does the same as on the page, and the header or note grows by it. *From Top*
  counts from the top of the page in a header. A footer and a note are laid out as if they began at the top margin
  and then put at the foot, so their last line stands where it always does and the lines before it higher up.
  *Up* ends at the top of the header.
- **In a cell** *From Top* and *From Left* count from the edges of the page. The row is as high as the last line
  needs.
- **Down** ends at the bottom margin, however far it should go. A line that begins with it and does not fit goes to
  the next page and counts from there; what follows an Advance in the middle of a line stays on the page.
- *From Top* and *Up* end 360 WPU from the edges of the paper.
- Text that goes up out of its cell: WP takes the height of the row from where that text ends, which can be less than
  nothing, and puts the rows below over it. wordexact puts the text there but keeps the height of the row (2 files).
- A note of which the advance does not fit on a page goes to the next one as a whole in WP. wordexact splits it.
- **Two headers.** In Header B *From Top* counts from the top of the page too.
- An advance *Down* in a cell that is higher than the rest of the page: WP puts the text at the foot of the page,
  wordexact takes it to the next page.

Fifteen more files, made for the review with other sizes and places, agreed but for the last point.

## 13. Heights corrected from WP's print

Small files were written by wordexact, printed by WP and compared row by row. All rows stand at the same heights
now, except where it is said.

- **Edge of the paper.** WP does not put text nearer to the edges than its printer can print: 348, 300, 300 and
  264 WPU (left, right, top, bottom) in the window without a printer, and 360 on all sides with a PostScript printer.
  A smaller margin in the file counts as this much.
- **Line spacing.** A code in the middle of a line, or in front of the Hard Return, holds for the whole line it
  stands in: the next line stands as far below as the new spacing says. A code in a line that wraps holds for
  the row that shows it. In a footnote the row
  keeps the spacing it began with (two files of the corpus).
- **Columns.** The space between two rows of columns is one line of the font times *Line Spacing Between Rows* times
  the line spacing in force. This is what was 112 WPU with a border and a spacing of 1.5; the border has no part in
  it. Not done: a line spacing at the start of the second column also changes the last line of the first.
- **Header A and B** on one page are printed over each other: both begin at the top margin, and the text begins below
  the higher one. Footer A and B both end at the bottom margin. wordexact put one below the other.
- **Footnotes below the text** begin one line below it. A line spacing in force does not count for that line.
- **Endnote Placement.** With *restart* WP writes `D8 08` with the number 1 behind the code; the code `D3 14` itself is
  the same with and without. The text behind it goes on right below the last note; the space between notes is only
  between them. Footnotes that stand right below the text have a free line above them only when endnotes are the
  last thing above them.
- **Text in a box of a set height** that is centred up and down is centred also when it is higher than its room or
  than the box. That was the header of `d8226e38bd20`. What is left there, 40 WPU, comes from the line height of CG
  Omega, which wordexact does not have.
- **Box fixed to the page in a footer.** A place counted from the margin counts in the footer, which is laid out as
  if it began at the top margin, and the footer grows to hold it. That was the line missing on page 81 of the same
  file, and on all its odd pages. A page number in a box or a cell is that of its page, not the one cached in
  the file.

## 14. WP 5.x files

What made page counts differ from WP's in 6 of the 25 WP 5.x files that still did, found in its converter's
output (`cvt`) and its print:

- **Table margins.** The definition has a top and a bottom margin behind the left and right ones (offsets 12 and
  14); they were not read. WP 5.x counts a margin from the inside of the line, WP 6 from the edge of the cell, so
  `cvt` adds 16 for a single and 48 for a double line: to the top and bottom margin of a row the thickest line of its
  cells there, and to the left and right margin of a column the thickest one of all rows. 1,022 of 1,046 rows and
  101 of 104 tables have `cvt`'s numbers. Not explained: the last row with a double line below it, and one file.
- **Margins.** A code holds the old and the new values. The old ones can be out of date; `cvt` writes a side also
  when it differs from the margin in force.
- **Page number** (`D8 03`): `D4 40` and `D4 41`, [Formatted Pg Num]: the page number with the text of its format. The
  format is the second text of 30 letters in `D3 12`, in which `02` stands for the number; it becomes `D1 18` with packet `62`.
- **A header code between a row and its first cell** belongs in front of the row.
- **Delay Codes in a table cell** count from the page that shows the cell.
- **Block Protect** starts without an end have no effect when another start follows.
- **A soft tab** to a stop between the right end of a double-indented line and the margin does nothing.

## 15. View > Web Page

Seen in WP: a warning, *Web View*, that formatting can be lost, with *Do not show me this message next time I choose Web
View*, Yes and No. Then a gray (`C0C0C0`) ground, text as wide as the window with margins of 0.1 inch, no page ends, and
220 WPU above every paragraph. Another view brings the document back.

The saved file of a Web page differs from the one before in three places:

- byte 6 (from 0) of the packet `6D` is 1, and WP shows its warning when it opens such a file;
- the style the document begins with has `D1 00` and `D1 01` (top and bottom margin 300), `D3 0F` (paragraph border,
  [note 32](32-format-menu-codes.md)) with a border packet without lines and a space of `C8` = 200 on every side, and
  `D4 1A` and `D4 1B` for Times New Roman 12 pt;
- the line ends are those of the window.

Page view took the codes out again.

wordexact writes the same codes (`crates/wp-core/src/web_page.rs`) and shows a file with this byte as a Web page. The
space between two paragraphs is 220 WPU whatever the size of the letters: nine paragraphs of each of 8, 10, 12, 18, 24 and
36 point stand as far from each other as in WP's window, to one pixel over the whole run (2027-01-02). The nine lines of
`phase2_gate.wpd` stand in WP's rows. Not explained: in the six documents that begin with a font size code all lines stand
4 to 10 pixels lower in WP, by the same amount from the first line to the last.

Differences:

- WP drops formatting that a Web page cannot have. wordexact keeps all codes and only does not show headers, footers, page
  numbers, watermarks, margins and paper sizes.
- WP has other menus in this view, and so has wordexact (`web_menu_entries` in `menus.rs`): without page setup,
  rulers, headers, shapes, line, paragraph and page formats, and with these:

  | Command | What WP writes |
  |---|---|
  | Format > Monospaced | character style with the system number `CC`: the face Courier, code `D4 1A` on and off |
  | Format > Custom HTML | character style `CD`: redline and double underline |
  | Format > Title | bit 2 of byte 6 of the packet `6D`, and the title as descriptive name of the summary `12`; the base URL as UTF-16 in a packet `07`, its number in bytes 2-3 of `6D`. What is typed as Meta info is not in WP's file, so the field is left out here |
  | Format > Text/Background Colors | bytes 8-22 of `6D`: text, link, visited and active link, background, three bytes each. The wallpaper is left out |
  | View > View in Web Browser | the page is written to a private directory and given to the browser of the desktop |
  | Insert > Line Break | `D0 14` with a byte `8D` in front of its second length; not built: it needs a line end of its own in the layout |

  Publishing writes title, base and colors, and custom HTML as it stands.
- WP asks for name and format at the first Save. wordexact saves the file as it is.
- Notes and headers are edited in a window of their own, as in Draft view.

## Narrow pages and the draft view (reviewer, 2027-01-02)
A page narrower than the window stands at its left edge in WP (75 %, page view and draft view), and now here too. In the draft view
WP's guide lines step where a margin changes, as in the page view; wordexact does the same. Not done: WP's draft view has white
ground instead of a page with edges, and shows the text of a comment in a gray band between the lines.
