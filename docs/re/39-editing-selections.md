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

## 3. Where it is in the code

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
