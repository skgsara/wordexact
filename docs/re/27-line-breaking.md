# 27: Line breaks, line heights and page ends

How WP 8.1 fills lines and pages. All rules were read from WP itself: from its own PostScript prints,
from the soft returns it stores when it lays a file out again, and from small documents made for one
question each. Units are WPU (1/1200 inch); font size `s` is in 1/50 point (600 = 12 point); `W` is the
width of the text area. All arithmetic is on integers.

Code: `crates/wp-core/src/layout.rs` and the files in `crates/wp-core/src/layout/`. Tests:
`crates/wp-core/tests/line_breaking.rs`, `note_pagination.rs`, `page_break_protection.rs`,
`table_pagination.rs`, and the unit tests of the files named below.

## 1. Widths

- Advance of a character: `round(WX * s / 3000)`, with `WX` in 1/1000 em. No kerning.
  In the window's Univers the letters kept as 537 (`a`, `c`, `e`, `k`, `L`) are 536.7 to 536.9 wide, so they are 89 and not 90 at 10
  points (440 lines of four old files, all equal with it, and lines of one letter at 9, 24 and 48 points, 2027-01-02).
- Space of a proportional font: `round(s / 9)`, whatever the font says. A fixed-pitch font has its own space.
- Letter and word spacing `D4 23` (letter % u16, word % u16): each letter grows by
  `floor(B * (letter - 100) / 100)`, where `B` is the average letter width of the font (the weighted
  average of a to z and space that TrueType calls `xAvgCharWidth`); a space grows by
  `floor(space * (word - 100) / 100)`. In WP's window a font of the printer moves in whole dots: there both
  are rounded to the nearest multiple of 4, halves away from zero (live probe with Courier, CG Times and
  Times New Roman, 20 percentages each, 2027-01-02). Its print uses the plain value.
- In a language other than the four kinds of English and "unset", WP 8.1 has no hyphenation module.

## 2. Where a line ends

- Left, right and centered text: a word fits if it ends at or before `W`.
- Full and All justification: a word fits if it ends at or before `floor(W * (256 + z) / 256)`, where
  `z` is the right hyphenation zone (`D3 03`, default 10). No further word follows a space that itself
  ends beyond `W`.
- Of several spaces at the margin two stay on the line and the others start the next one. One space beyond the
  margin is enough to end the line if a code that changes something stands between it and the hard return: the return then
  has a line of its own. So do attributes that begin or end, ends of styles, paragraph, line, letter and word spacing,
  line height, colour, justification, margins, hyphenation, Widow/Orphan, a start of Block Protect and Conditional End of
  Page (18 kinds live, with the space 47 WPU beyond the margin; a note here said before that colour and spacing do not). A code
  that sets what is set already does not. Not with full justification while the space is inside the zone.
- A word can be divided after a hyphen character (`84`) and at an em dash. Digits stay with the word they touch.
- A line beside a graphics box is filled if the room is at least two average letters of the font wide
  (166 WPU in 12 point Times). If not, text and empty lines go below the box. Every such room of a row
  is filled, from the left ([note 23](23-native-graphics.md), "Text beside boxes").

### Tabs, indents and aligned text (`E0`)

- A code with flag `40` has no effect; WP sets the flag itself. It passes over all of these codes in
  centered and right-aligned text, over everything that follows Flush Right on a line, and over a
  second Center on Margins.
- A tab or indent with no stop left on the line goes to the next line and is measured from the margin.
  The text before it stays, also its last word. A stop exactly at the right margin counts as no stop,
  except for a right tab. Text after indents that went to the next line begins where the indents of the
  paragraph end.
  An indent that finds no stop there either starts over at the margin of the paragraph.
- An indent holds to the end of the paragraph, also across soft page and column ends. A hard page or a
  hard return ends it.
- The stop before a position is the nearest tab stop to its left. The place a tab set is measured from
  counts as a stop (WP 8.1 writes it as a first entry at 0): the left edge of the paper, or for stops
  that go with the margin the place `margin - origin`, which is the margin itself if the set was stored
  with origin 0. Nothing lies left of the place 348 from the left edge of the paper, the leftmost one
  WP's printer reaches; a stop further left, or no stop at all, means that place.
- Full justification in a paragraph with an indent: the zone has no part of the width that the indent takes
  from the line (60 live documents).
- Tab stops measured from the edge of the paper move with the left binding offset, as those that go with the
  margin do (WP's print of `d803`).
- In a paragraph with an indent, a tab or indent that finds no stop on its line is passed over.
- Codes behind a Back Tab do not start the line again at the margin: it begins where the Back Tab went to.
- Flush Right and Center on Margins go by the margins of the page, also behind a double indent, and end the
  indent of the paragraph. On a line that the text before fills they begin the next one.
- A double indent (`E0 38`) moves the right margin in by the distance from the stop before its own stop
  to its own stop. A double indent that would leave no room between the two indents is passed over
  (20 WPU of room are enough, 0 is not).
- Back Tab (`E0 00`) moves the pen to the stop before it, also after text; what follows is printed over
  the text, and the line is measured from the pen. Several in a row go back stop by stop. With nothing
  but tabs before it on the line, the line starts at that stop.
- `E0 10` and `E0 12` are hard left tabs and stay left tabs at any stop; `E0 11` and `E0 13` take the
  kind of the stop.
- Right, center and decimal text that is too wide for its place goes back over the text before it. Text
  set at the margins (`E0 40`, `E0 80`) goes back to the left margin and only then wraps. Text at a
  right or decimal tab stop goes back to 348 from the left edge of the paper, the leftmost place WP's
  printer reaches, then grows to the right and wraps at the right margin (stop at 7000, words of 189
  with spaces of 67: 26 words end at 7000, 28 at 7449, 32 at 8473, and of 36 the first 34 end at 8985).
- Text at a center tab stop that is too wide. WP places all the text up to the next tab or the end of the
  paragraph as if it were centered on the stop, but not left of 348, and ends the line at the last word
  that ends at or before the right margin. Then it does the same with the line it has just made, and
  stops as soon as the last word of the line, centered again, *begins* before the margin, or after three
  rounds. Cutting text that is wider than the room from 348 to the margin counts as the first round. So a
  line can end beyond the margin, and a longer paragraph can have a shorter first line. Checked 2027-01-01
  in live WP with two words (245 and 512 wide, space 67), 4 to 61 of them, and center stops at 2500, 3500,
  4300, 5000, 7000 and 8000: all 713 line ends are equal. Not tried: text before the tab, several fonts in the text.
  In headers made of one line the rule is not applied.
- Dot leaders: the dots stand on a grid that starts at the left edge of the paper. Its step is one dot
  and one space of the font (50 + 67 = 117 in 12 point Times), whatever the left margin. A dot is set at
  every grid place from the end of the text before the tab on (no gap is needed: `alpha` ends at 1634 and
  the first dot is at 1638), as long as the dot itself ends at or before the text that follows (the last
  dots before text at 5000, 7800 and 8620 are at 4914, 7722 and 8541). This is what WP's window shows
  (pixel columns of two screen shots at 100 dpi, left margins 1200 and 1260). WP's PostScript print
  differs: there every width is a whole number of 1/300 inch, the step is 120, the grid starts at the
  left margin, the first dot keeps at least a space from the text (gaps of 64 and less are left empty,
  76 and more are used) and the last one ends a whole step before the text. wordexact follows the window.
- `D3 0A` to `0D` (paragraph spacing, first line, left and right adjustment) take effect in the next paragraph.
- Binding offset `D1 0F` (edge u8: 0 left, 1 right, 2 top, 3 bottom; width u16) adds to the margin of its
  edge on pages with an odd number, and to that of the opposite edge on even ones. Tab stops, tables, columns,
  headers, footers, notes and page numbers move along. A code in the middle of a page holds for the text
  that follows it, in WP's window as here (measured 2026-12-31: a line, the code for 600 at the left
  edge, two more lines; the first line starts at 1200 and the others at 1800). WP's print was not checked.

### Codes WP puts in itself

| Code | Meaning |
|------|---------|
| `87` | A hard return hidden at the top of a page. It counts as a return again elsewhere |
| `B9` | A return in front of a paragraph format code inside a line |
| `BC` | In converted files: where the old line ended. No effect |
| `E2 01`, `E2 02` | Bracket stored soft breaks. No effect |
| `8D` .. `8E` | Text below the end of a table row of fixed height. Not shown, not counted |

## 3. Height of a line

- Proportional fonts: `floor(s / 3) + 24`. Fixed-pitch fonts: `floor(s / 3)`. Bold and italic do not count.
- The baseline comes from the cap height and the depth of the font. In a line with several fonts the
  greatest ascent and the greatest depth are added.
- Superscript is raised by 39% of the size and subscript lowered by 21% (41% and 22.4% in the Times of a
  PostScript printer). Both count in the height of the line.
- Tabs and other `E0` codes do not count. A line that holds nothing else has the font at its end.
- Fixed line height `D3 00` (u16, 0 = automatic): every line is that high, whatever its fonts, and the
  baseline is at `floor(height * 3 / 4)`.
- Line spacing multiplies the height and is rounded down. The added space is below the text, so the last
  line of a page needs only its plain height. The last line of a table cell is never spaced.

## 4. End of a page

- A hard return that does not fit any more becomes dormant (`87`) and takes no room on the next page.
  Only `E2` codes and the marks for Undo (`F1`, `9B`, `9C`) may stand between it and the return before it. Behind
  Delay codes that take effect on the page it is shown.
- Widow/Orphan (`D1 06`) leaves no single line of a paragraph at the foot or the head of a page.
- Block Protect (`D4 26`, `D4 27`) includes the whole line in which it ends. In a table it keeps the
  rows together, unless they are taller than a page.
- Force Page `D3 13` (u8): 0 even, 1 odd, 2 new page. The text goes on at the next page with such a
  number, after an empty page if need be. A new page is not begun when the code is in the first line.
- A page box whose page has no room for the text before its code goes to the next page with everything after
  the code. The page ends at the code, also inside a line, which is then not justified. Text that reaches only
  into the space around the box stays. Not done for pages with columns, which do not give way to page boxes here.
- A table cell over several columns has the left and the right margin of its first column (print of 14 shipped and
  native files). A centered or right-aligned table wider than the page's room begins at the left margin.
- A hard page behind text in newspaper columns ends the page if the last line of text, or an empty line behind it, has
  room in one of the columns, however far down the longest column reaches. With all columns full a new page comes
  first (live probe; `dcf8`).
- Footnotes may begin in the line spacing of the last line of text: with double spacing its second half does not
  count when WP sees how much of the notes fits (9 files with double spacing, 1,600 lines).
- Whether a line fits on the page goes by the larger of its height and the height of a line in the font in force where
  it begins, in front of its own codes (live probe, 8 documents: a line in 9 point after text in 12 point goes to
  the next page though there is room for 9 point).
- The codes that WP writes into the text where Delay Codes came due (`D1 16` .. `D1 17`) repeat what `D1 15` holds. They
  say nothing for the layout, which counts itself; read as codes of their line they changed the margins and headers
  of the page before (found by laying out 283 files of WP 5.x as WP saved them: 20 files, 10,000 lines). If Widow/Orphan
  is among the codes that come due on the next page, this page already leaves no single last line for it.
  Headers, footers and Delay Codes set between columns count as others do.
- Center Page counts the footnotes of the page as used.
- A paper size code behind a line, a table or a box begins a new page, also if the size is the same, also inside a line.
  Margins, headers and footnotes in front of it belong to the page before. With only codes behind it no page follows (20 documents
  printed by live WP, 2027-01-02).
- Paper size `D1 11`: without a printer WP lays landscape paper out as portrait; its print is landscape.
  wordexact does as the print does.

### Notes

- Between the text and the first footnote: 192 above the line, 16 for it, 192 below it. Between notes:
  200. `D1 0E` (above u16, below u16, 0, width of the line u16) and `D1 07`, `D1 08` (between notes) change this.
- A note that does not fit goes on on the next page if two of its lines fit here. If not, the whole line
  with its number moves.
- After a table the footnotes can begin right below the text of the last row; its bottom margin (48) does not count.
- Text that ends with a hard return has an empty line below it, in notes as in headers and footers.
- Headers, footers, notes and watermarks begin with side margins of 1200, wherever the document sets
  others: in its text, before its text or in its initial style. Only the line of a page number has the
  margins in force.
- Footnotes of newspaper columns, balanced or not, stand below the text of their own column, in its width,
  and all at the foot of the row of columns. A line whose note does not fit goes to the next column. Text
  after such a row, also another row of columns, starts a new page.
- Footnotes of parallel columns, with block protect or not, are printed as endnotes, in the order of their
  numbers and in front of later endnotes.
- Endnotes begin on the empty line behind the last hard return, or below the space under a last row of columns.

### Columns

- Balanced columns: each column takes lines until it is at least as high as the average of what is left for
  it and the columns behind it, or until the page is full. The notes of the row count: 400 once, their
  lines, and 200 between two of them.
- The space below a row (spacing of the column definition) is in lines of the font at the end of the row.

### Paragraph borders (`D3 0F`)

One frame goes around all paragraphs in a row with the same border. The top line and its inner space
stand above the first line, the inner space at the bottom below every paragraph, and the bottom line at
the end of the frame. Automatic space is 33 inside at the top and the sides; at the
bottom it is 33 outside of the line ([note 37](37-format-commands.md)). The last line of a page needs room for the foot of the frame, and the frame opens again on the next page.

## 5. State

- Attributes are counted: after two On codes one Off leaves the attribute on. WP 5.x does not count, so
  WP's converter writes an Off for every On.
- What is set in a table cell (attributes, paragraph format, line spacing) holds after the cell, except justification.
- Styles (`DD 00` .. `03`): at its end WP runs the Off codes of the style's packet `30`, whether or not
  the document has them. Byte 27 of the packet has a flag `10`. If it is set, the Off codes hold as they
  stand. If not, each brings back the value from before the style. Codes that the Off part does not name
  stay in force. Paired paragraph styles (`DD 04` .. `07`) follow the codes stored in the document.
  Code: `layout/style_end.rs`.

## 6. The font a text is laid out with

A descriptor (packet `55`) names a font that may not be installed. WP picks the installed face nearest to
it by a score that is not known; `crates/wp-core/src/font_choice.rs` holds the choice for all
descriptors in the test files and a guess by kind for others.

- A descriptor with bytes 20 and 21 = `00 10` is a printer font. WP has only four kinds of these: Times,
  Univers, Courier and a narrow fixed-pitch one (average width below `3C`).
- Other narrow fixed-pitch fonts (family not `03 61`, for instance `Letter Gothic`) get in the window the face whose letters are
  nearest in width: with the average width of the descriptor times the size (1/50 point) up to 26,200 the line printer's (72 WPU),
  up to 32,700 Courier at 10 point (100), above that Courier at 12 point (120). Six average widths at 36 sizes, 2027-01-02.
  Not followed: with `3A` and `3C` the first limit is lower (24,000).
- A descriptor whose measures are all 0 is found by its name alone. WP then knows Times New Roman and Arrus;
  `CG Times Regular`, `Courier Regular`, `Garamond Antiqua` and others come out in Bank Gothic Medium (page numbers of
  four files).
- Bold in print (30 descriptors of printer fonts with weight `90` or more, each put into a document and printed,
  2027-01-02): Courier and slanted faces are bold. Upright Helvetica is bold from an average width of `32`
  (regular up to `2F`), upright Times from `2E` (regular up to `2C`). Without a name both are bold. Class 5
  (byte 18, low half) is Courier. Of 392 descriptors, 332 had the width of WP's letters before this. Still different:
  fonts that WP fills in from its Cyrillic, Aachen or OCR-A faces for damaged measures, and some `Univers Regular` of
  one printer that came out in Times.
- Damaged Font codes of WP 5.x files hold text in place of measures. Their descriptors have weight `20` or `30`, and WP
  prints most of them in Aachen (8 descriptors in 12 files; two kinds come out in OCR-A and Belwe Light, which
  wordexact does not do). Text in Aachen also switches the spaces of the printer's fonts to their own width.
- Printer fonts of family `07 99` (`Wingdings`) are printed in Aachen. Script fonts (kind `1C`) go by their family.
- WP writes the metrics of the chosen face and prints with it, so the choice decides the line breaks.
- The two fixed-pitch printer faces cannot be scaled; WP's window lays them out in the sizes they have
  (`font_choice::printer_size`):

  | Face | Size asked for (1/50 pt) | Letter | Line |
  |---|---|---|---|
  | Courier | 199 to 236 and 296 to 527 | 100 (12 to the inch) | 166 |
  | Courier | any other; measured 10 to 198, 237 to 295 and 528 to 3000 | 120 (10 to the inch) | 200 |
  | Line printer | any; measured 100 to 1600 | 72 (16.67 to the inch) | 149 |

  These edges are those of one font descriptor (`Prestige Elite 16.67cpi` of `eeb3`). WP chooses by
  descriptor: `Courier 12cpi` of `2ad3` gets the 10 point face from 205 to 241 and from 250 to 550, and
  the 12 point one up to 203, at 245 and from 555 on. Both agree on 205 to 236, 296 to 527, up to 198
  and from 555 on; wordexact uses the first descriptor's edges for every such font.
  A size attribute on these faces is not a scaled size in WP either, and is not implemented: Large on
  12 point Courier gives a proportional face (21 letters 3987 wide, line 264), Large on 7 point Courier
  the 12 point one, Fine on 12 point Courier the line printer face, Fine on 7 and 10 point a face about
  79 wide with lines of 124. wordexact takes the Courier size nearest the scaled size by the table above.
  Where the 8 WPU lie by which the line printer's line is higher than a third of
  8.5 point is not measured either; wordexact puts them above the letters.
  WP's PostScript print scales these faces instead, so such a file can have other page ends in print:
  `eeb3` has 11 pages in the window and 7 in print, `dfca` 17 and 14, `2ad3` 31 and 30. wordexact
  follows the window here.

The faces themselves are Corel's and cannot be shipped. So wordexact keeps the widths apart from the
letters (`crates/wp-render/src/metrics_table.rs`), and any font can draw.

- The widths of the six printer faces (Times in four versions, Univers upright and italic) come with the project:
  `crates/wp-render/assets/metrics/printer-faces.txt`. They were measured: test documents with every character
  at a size of 3000 units were laid out by WP 8.1, and the distance from one character to the next in its
  output is the width. The project owner approved shipping numbers measured in this way (2026-12-31).
- The ASCII widths (33 to 126) of 14 of WP's own faces come with the project too:
  `crates/wp-render/assets/metrics/wp-faces.txt`, made by `python3 scripts/measure_wp_widths.py`. It sets
  every character at 60 point, where WP's advance in WPU is the width in 1/1000 em, four to a line, and a
  macro reads `?Position` after each character. Faces: Roman-WP, Bitstream Arrus and Helve-WP in four
  styles each, Humanist 521 Condensed and Bold Condensed. A second run gave the same numbers. Bold text
  in Helve-WP has the widths WP gives it (`A` 711, `M` 821), which are not those of Helvetica Bold.
  WP's `|` is wider than the face's own (515 in Roman-WP).
  The characters of sets 1 and 4 were measured in Roman-WP as well but are left out: with them fewer
  line ends of the test files equal WP's (20,040 against 20,060 with Corel's faces visible), so in running
  text WP takes some of them from elsewhere.
- Not measured: WP character sets 5, 6, 8 and 10 and one character of set 4 in Times Bold Italic and Univers Italic. Times Bold and Univers
  upright stand in for them, marked by `like` in the file.
- Widths copied from Corel's font metrics files are not measurements and must not be added. For other faces
  that are not installed the widths of the font that draws are used.
- A local file (`WORDEXACT_METRICS`, or the gitignored `reference/metrics/wp81.txt`) can add or replace faces.

How near the free fonts come (letters and digits, 62 in all, within 1/1000 em):

| WP's face | Free source | Equal |
|-----------|-------------|-------|
| Roman-WP, Helve-WP, Courier-WP | TeX Gyre Termes, Heros, Cursor (bundled; GUST Font License) | all but 2 letters, except Helve-WP Bold |
| Printer Times | Termes or Adobe Core 14 metrics (free with notice) | 46; bold 57, italic 49, bold italic 48 |
| Printer Times | groff `devlj4` (GPL; HP LaserJet 4) | 62; bold 59, italic 50, bold italic 50 |
| Printer Univers | Heros or Helvetica | 8 |
| Printer Univers | groff `devlj4` | 42 at the best scale |

## 7. WP 4.2 and 5.x files

- The initial font is the first entry of the font list in the prefix: packet `0F` (WP 5.1, 86 bytes an
  entry, names in packet `07`) or packet `30` (WP 5.1 for Windows, 171 bytes). `wp5_import/fonts.rs` has
  the fields. A few Windows files lack two bytes in the first entry. WP then reads a wrong size, which
  shows in the page number, and wordexact reads the same.
- Bytes 5 to 22 of a Font code describe the font: byte 9 bit `04` fixed pitch, bit `10` serif; byte 11
  bit `20` bold, bit `08` italic.
- Paper size `D0 0B` holds the old form and then the new one from byte 95, height before width. WP writes nothing
  if both are the same.
- Footnote options `D2 03`, endnote options `D2 04`: 78 bytes old, 78 new. The new ones start with line spacing and
  the space between notes. WP writes `D1 07` or `D1 08` before the next note if the space differs from 200.
- Page Number Position is written with the font of its place.
- Binding offset: word 6 of prefix packet 6 becomes `D1 0F`.
- The index of the prefix can go on for thousands of blocks.

## 8. Results

`python3 scripts/compare_real_files.py compare` counts pages and soft line ends that are equal to WP's.
Run without Corel's fonts, that is from a folder without `reference/`:

| Widths from | Legacy: pages of 283, line ends of 133,383 | Native: of 49, of 20,307 | Shipped: of 99, of 406 |
|---|---|---|---|
| Before this work (native and shipped counted from 19,186 line ends) | 164, not counted | 33, 7,535 | 90, not counted |
| Bundled fonts only | 258, 103,613 (77.7 %) | 46, 13,787 (67.9 %) | 90, 264 |
| and groff's HP metrics (GPL, test only) | 253, 119,644 (89.7 %) | 45, 16,164 (79.6 %) | 90, 266 |
| and measured widths of the 6 printer faces (`what a build has today`, before 2026-12-31) | 258, 121,327 (91.0 %) | 46, 19,583 (96.4 %) | 90, 266 |
| and widths of 33 Corel and Bitstream faces from their metrics files (local only) | 258, 121,442 (91.0 %) | 46, 19,883 (97.9 %) | 96, 296 |
| 2026-12-31: tab stops, sizes of the fixed-pitch printer faces, merge commands | 239, 127,596 (95.7 %) | 46, 19,760 (97.3 %) | 93, 266 |
| and measured widths of 14 of WP's own faces (**what a build has now**) | 239, 127,632 (95.7 %) | 46, 19,802 (97.5 %) | 97, 294 |
| the same with Corel's faces visible | 239, 127,713 (95.7 %) | 46, 20,060 (98.8 %) | 99, 296 |

The line `what a build has today` and the one below it were counted after the repairs of 2026-12-31,
the second with the installed Corel faces visible (95 shipped files without them); the lines above
them were counted before.

The last three lines count a native or shipped file as equal in pages if its count equals that of WP's
window or that of WP's print (`printed_pages` in the cache; for the legacy files only the window count
is there). Counted the same way, the state before these three lines was 238, 121,328 legacy; 46, 19,583
native; 93, 266 shipped; and with Corel's faces 238, 121,443; 46, 19,883; 99, 296.

With the widths and baselines of 41 faces and the characters of sets 1 to 10 measured from WP's own print
(`scripts/measure_print_faces.py`, table `print-faces.txt`), a build as users get it gives on 2027-01-01: line ends
127,723 of 133,383 old files, 20,061 of 20,306 native, 296 of 404 shipped; page counts 257 of 283, 47 of 49, 99 of 99.
The native figures are the same with Corel's fonts.

### Known differences

- `packing`, `qcashflw` and `sign4`: WP's print has 1 page as here; only the page count in WP's window is 2.
- Four long WP 5.x files (`a155`, `8a07`, `698f`, `1fb0`) make up most of the unequal line ends. For the
  two that were printed, WP's print agrees with wordexact and not with the view WP saved.
- Imported equations are no longer too high. In WP's print of `448901` (49 pages, as here) 108 of 127 gaps of
  more than a line and a half between lines of text have exactly WP's height; the others are 83 to 498
  too high or too low, in sum 1.4% over WP's. In `190550` WP gives most rows of the tables and some displayed
  lines more height than wordexact (152 to 312 WPU each); not explained.
- One file (`2be9`) has footnotes that WP prints as a single line running off the page. This is not imitated.
- Bullets and symbols of sets 4, 5 and 6 come from fonts of other widths.
- `planweek`: 2 pages here without Corel's faces, 1 with them; WP's window has 1 and its print 2.
- Lines below 2.6 point were too high here (63 against 57 at 2 point); repaired 2027-01-01. WP's
  lines are a third of the size plus 24 at every size tried: 40, 49, 57, 62, 64, 65, 67, 74 and 90 at
  1, 1.5, 2, 2.28, 2.4, 2.5, 2.6, 3 and 4 point. Below 2.6 point the part of the line under the
  baseline comes out negative, and wordexact had added its amount instead of taking it off.
- `[Adv Right]`: `abc`, an advance of 100 to 1234 to the right or of 100 and 300 to the left, and more
  text end where WP's lines end (11 lines). The 4 WPU seen earlier were not found again.

### Pages that differ from WP's window, measured with the cursor walk (2026-12-31)

- `c4ad` page 20: the text is in Roman-WP. With the free face that draws it here one line is 1 WPU short
  of the margin and stays whole; WP's line is a few WPU longer and wraps, and a protected block then
  moves to the next page. With Corel's Roman-WP visible every line end of the page equals WP's. The
  cause was the width table of this face; with the measured widths of section 6, 444 of the
  file's 445 line ends and its page count equal WP's.
- `44de` (was 9 pages here, 10 in WP; now 10): its footer is `[Font Size 9.96pt]`, a file name code,
  `[Font Size 11.46pt]`, Flush Right, hard return, and WP gives it 215 + 215 where wordexact had
  190 + 215. Two rules were found on 2027-01-01 with footers made for the purpose (text of the page in
  lines 10 WPU high, so that the place where it ends gives the height of the footer to 10 WPU):
  - In a footer, a Flush Right that only a hard return follows has the height of the font in force.
    Footers with 9.96 point `x`, a size code, Flush Right and a hard return: with a code for 11.46
    point the footer is 426 to 436 high (215 + 215), with one for 18 point and a second line `z`
    966 to 976 (3 x 324). Without the hard return, without Flush Right, with a tab instead, or with
    the code behind Flush Right the first line stays 190, as it does in the text of the page (there the
    line was measured directly: 190). The file name code plays no part: text in its place gives the same.
  - Size codes with flags `87` and `86` are a pair. The `86` code brings back the size that was in
    force before the `87` code, whatever size is written in it, and does nothing if no `87` code is
    open (12 point text, `87` 24 point, text, `86` with 6 point written in it, text: the last text is
    12 point; with `80` in place of `87` it stays 24 point; `86` then `87`: the first does nothing).
    The pairs do not nest: after `87` 30 point and `87` 24 point in 14 point text, one `86` gives
    14 point again, and a second `86` does nothing, also when a plain 18 point code stands
    between them (it stays 18 point).
    Other low flag bits were not understood (`81`/`82` set the whole line in the last size).
  Checked again on 2027-01-01 in WP's print with 44 such footers (codes for 11.46, 14, 18 and 24 point; with
  and without a second line, Flush Right or text behind it; 24 sizes of body text with lines 57 to 111
  high): the baselines of the footer, the last line of the page and the number of lines are WP's in all
  44. The earlier reading of a footer 24 higher with an 18 point code came from the 10 WPU high lines
  used to measure it, not from the footer.
- `d822`, pages with a header that holds a paragraph box 243 below its top: WP's text starts at 1945,
  here it started at 1420. The header is a box with 200 WPU of space around it and a hard return. WP
  keeps text out of the space above a box too, as soon as the box is lower than the top of its
  paragraph: the first line would end 19 above the box, so it and the next four rows stay empty
  (`B0` codes in the file) and the two lines of the header follow below. Measured apart with boxes 300
  to 600 below their paragraph and 120 around them (a line beside the box as soon as it reaches into
  that space: at 330 yes, at 350 no; at 560 yes, at 600 no). Now equal: the page count is WP's 85.
  (The earlier reading of this header as a graphics line was wrong: `DF 01` and `DF 02` are boxes.)
- A font size code at the end of a line, before or after Flush Right, Center, a tab or an indent,
  does not raise the line in WP (10 point text, 24 point code: the line stays 190); a space after the
  code does. wordexact agrees in all 16 cases tried.

**2027-01-02**, as users get it: line ends 132,701 of 133,383 old files, 20,192 of 20,319 native, 316 of 405 shipped; page
counts 274 of 283 (WP's window or its print), 48 of 49, 99 of 99. About 190 of the 682 old line ends that differ are
differences of counting: WP's copy of `82d6` has its lines beside a bullet broken anew in another way than WP prints them, and
a line that ends at a hyphen with `BC` behind it is not counted as ended in WP's copy (`d4dd`).
The same script with the build of 2027-01-01 gives 127,873, 20,165 and 316: the line ends of shipped files rose from 304
because the reference was made anew (the old one lost a space at some line ends), not by the program.

The old files were also printed by live WP (285; the prints are kept outside the repository, and seven of them stop early)
and compared line by line: 273 of the 278 whole ones have WP's number of pages (not `0846` 60 for 62, `2be9` 30 for 28,
`b290` 32 for 33, `e83f` 18 for 19 and a WP 1 file of the Macintosh), 212,006 of 226,349 lines stand at WP's height, 7,097 of
7,910 rules.

`compare_print.py --as-users`: lines at WP's height 84.3% native, 93.3% shipped, 86.0% fixtures; page counts 46 of 48, 96
of 97, 13 of 14. Measured with the same script and references the build of 2027-01-01 has 78.6%, 89.6% and 86.0%; the 80.4%
given for shipped files before came from the old references.

Old files with another count in the window (here, WP's): `4d9d` 22, 21; `9c13` 52, 53; `1ff0` 58, 57; `2be9` 30, 28; `409d` 29, 28;
`67e3` 123, 122; `76ed` 36, 35; `c9c4` 36, 35 (34 in print, here as well); `f139` 107, 108. In print all but `2be9` are right
(`f139` is not known: its print stops early). `1ff0` has a damaged box code, behind
which WP goes on reading 5,900 bytes further on; how it finds that place is not known. In `2495` (native, Cyrillic) WP
prints one letter a line off the page from page 11 on; not imitated. Its page count here is right in the window (73) and 72 for
74 in print. `d39c` has 215 pages in the window (WP 214), 213 in print as WP.

### Page counts of the old files (2027-01-01)

This list is older than the figures above and no longer holds for most files.

44 of the 283 old files have another page count here than in the cache of the comparison. They were
looked at again in live WP 8.1 in two ways: the line walk (a new page begins where `?Line` falls), and
a copy saved after `PosDocBottom`, in which the page ends of the text are counted as codes (`D0 03`,
`06`, `08`, `09`, `16`, `19`, `1B`, `1C` and their single bytes). The second way misses pages that no
code ends: those of a table that goes on, and pages that hold only endnotes.

- **The cached count is too low where page numbers restart.** The macro of the comparison takes a
  page for new when `?Page` changes or `?Line` falls; a page with the number and first line of the
  page before it is not counted, and the count stops there. By the line walk `84be` has 3 pages
  (numbers 0, 1, 2; cached 2) and `d3cc` 7 (numbers 1, 1, 2 .. 6; cached 6), as here. By the codes
  eleven more files have the count they have here and one page less in the cache: `4d9d` 22, `1ff0` 58,
  `2bb5` 20, `3aea` 17, `409d` 29, `67e3` 123, `7275` 18, `ae5e` 13, `b3ca` 17, `ddf1` 6, and `da95` 7
  (cached 8). `ccb1` has 10 by the codes, 1 in the cache and 11 here. The cache was left as it is; the
  figures of the comparison still count these files as unequal.
- **Endnote pages are not counted by WP's cursor**, which cannot go behind the last text (`03db`: 43
  endnotes, 4 pages of text in WP as here, 6 pages here with the notes).
- `82d6` (54 pages in WP, 11 here): WP's own converter turns the automatic paragraph numbers of
  WP 5.1 (`D8 01`) into `D3 0E`, `D8 06` and a number between `D4 32` and `D4 33`, and WP then ends a
  page in front of each such paragraph and twice more inside the number (`D0 06`, `D0 16`, `D0 16` in
  the copy it saves). Not imitated.
- Still different by the codes (WP, here): `1fb0` 194, 216; `bf00` 121, 114; `9c13` 53, 48; `698f`
  286, 281; `4823` 62, 66; `76ed` 36, 40; `02da` 279, 282; `0389` 88, 90; `10f3` 29, 31; `d595` 25,
  27; `bc02` 4, 6; `7f1a` 3, 1; and one page in `621c`, `2be9`, `4c2d`, `6470`, `d521`, `2168`,
  `2424`, `3219`, `627f`, `9317`, `95bc`, `a49f`, `b14e`, `c9c4`, `dcf8`, `efde`.
- `7f1a`: a picture as high as the page, anchored to the page, stands behind the last text. WP ends
  the page in front of its code and sets the picture on page 2 and the last empty line on page 3.
  Measured apart with ten lines and then a page box at the top of the page: a box 1000 high stays,
  and the lines before its code go below it (or beside it); a box 9000 high, which leaves no room for
  those lines, goes to the next page with everything after its code, and the ten lines stay where
  they were. wordexact does this since 2027-01-02, except on pages with columns (`24be`), which do not
  give way to page boxes as WP's do.
- Leading after a hard return (`D9 05` of WP 5.1): WP's converter writes the paragraph spacing
  `1 + extra / line` as wordexact does. The comparison of codes finds four such values unequal in three
  files (`76ed` 2.0 in WP and 1.858 here, `10f3` 1.602 and 1.5, `6470` 2.020 and 2.205 against 2.0):
  the line height that is divided by is another one there. It is the one that is set, where one is (2027-01-02).
- `409d`: the left margin is equal now; its unequal line ends come from the widths of its font.

## 9. Measuring with the cursor walk

`python3 scripts/wp_line_probe.py --display N file.wpd ...` opens each file in live WP 8.1 and lets a
PerfectScript macro walk down line by line. For each line it records `?Page`, `?Line` (top of the
line) and `?Position` at the end and at the start of the line, converts inches to WPU, and prints them
beside the lines of `wp-cli layout`; unequal rows are marked. It also keeps WP's reflowed copy
(`--save-docs`), whose soft line ends are counted as in the comparison. About 20 seconds a document.

Reading the result:

- At the start of a line the cursor stands in front of indent and tab codes, so the first line of an
  indented paragraph reads as starting at the margin.
- `?Line` does not include a top or bottom binding offset.
- Inside balanced columns `?Line` can be stale; use the codes of the reflowed copy there.
- At a page end the walk can skip a line or two (seen once after many narrow lines); the stored soft
  line ends are not affected.
- WP lays a file out only as far as the cursor has been. A copy saved after a short walk has no line
  and page ends beyond that place.
- In a table cell the walk does not advance (`?Line` stays at the first line of the cell). Start below
  the table, or walk upwards from the next page.
- Stored soft line and page ends are removed before WP opens a file, as in the comparison, because WP
  keeps them where it sees no reason to lay out again. `--keep-soft-ends` leaves the file as it is.

Measured with it on 2026-12-31 (12 point Times, margins 1200, right margin at 9000):

| Document | WP |
|---|---|
| `[Tab][Tab]in two[Back Tab]back` | ends at 2778: `back` starts at 2400 |
| `pi rho sigma tau` + 1, 2, 3 Back Tabs + `x` | `x` ends at 2500, 1900, 1300 |
| `ab cd` + 2 and 4 Back Tabs + `x` | 700 and 448 |
| `exact[Tab][Back Tab]x`; `[Tab]pi rho[Tab][Back Tab]x` | 1300; 1900 |
| stops 2000, 3300, 5000 from the paper edge; text to beyond 3300 + 2 and 3 Back Tabs + `x` | 2100 and 448 |
| Back Tab at the line start with stops from the paper edge at 2000..; 300..; 700..; twice with 700.. | `x` at 348; 348; 700; 348 |
| Back Tab at the line start with stops 0, 2000, 3300, 5000 from the margin (origin 0) | 348 |
| 1 double indent, default stops | lines from 1800 to at most 8400 |
| 5, 6, 7, 8 double indents, default stops | from 4200 to 6000; 4800 to 5400; as 6; as 6 |
| 1 double indent, stops 2400, 4800 from the paper edge | from 2400, last letter at 6884 (limit 6948) |
| the same, 2 double indents | as 1 (the second leaves no room) |
| stops 1800, 2400 from the paper edge, 1 and 2 | from 1800, at 7514 (7548); from 2400, at 6884 (6948) |
| stops 0, 1200, 2400 from the margin (origin 0), 1 | from 2400, at 7745 (7800) |
| stops 0, 600, 1200, 2400, 4800 from the margin (origin 0), 1 | from 1800, at 8375 (8400) |
| stops at 0 and at 3890, 3900 or 3950 from the margin (origin 0), 1 | from 5090 to 5110; passed over; passed over |
| stops stored as 1200, 1800, 2400 with origin 1200 (so one is at the margin): 1 double indent; indent and Back Tab; indent, `y`, 2 Back Tabs | lines from 1800 to at most 8400; `x` at 1200; `x` at 1200 |

The tab sets of these documents were written by wordexact, which like WP 8.1 begins every set with an
entry at 0. A converted WP 5.1 file (`2830` of the corpus: margin 1500, stops stored from 2100 on with
origin 1500, no entry at the margin) has its double-indented lines broken by WP as if the right margin
moved in by 2100 - 348.

Fixed-pitch printer faces (the font codes of `eeb3` and `2ad3` with other sizes written into them, 20 `M`
and a line with `x` at each size):

| Face and sizes (1/50 pt) | Letter, line |
|---|---|
| Courier 300, 350, 400, 425, 450, 500, 510, 520, 521 to 527, 297, 299 | 100, 166 |
| Courier 250, 260, 280, 290, 291, 293, 295, 528, 529, 530, 540, 549, 550, 600, 650 to 1200 | 120, 200 |
| Line printer 250, 300, 350, 400, 425, 426, 450, 500, 600, 800 | 72, 149 |

Measured again in review, each size in a document of its own and all in one (no difference), with a size
code and a face code both carrying the size:

| Face and sizes (1/50 pt) | Letter, line |
|---|---|
| Courier (`Prestige Elite 16.67cpi` of `eeb3`) 199, 200, 225 to 236, 296, 297, 410, 527 | 100, 166 |
| the same, 10 to 198, 237 to 295, 528, 1300, 2400, 3000 | 120, 200 |
| Courier (`Courier 12cpi` of `2ad3`) 205 to 223, 225, 235, 240, 241, 250 to 295, 296, 350, 500, 527 to 550 | 100, 166 |
| the same, 150, 190, 200, 201, 203, 245, 555 to 601, 700, 1000 | 120, 200 |
| Line printer (`LinePrinter Regular` of `2ad3`) 100, 200, 1000, 1600; 350 and 600 in bold | 72, 149 |

A face code alone (`D4 1A`) with another size in it does not change the size in WP. Since 2027-01-01 wordexact does not
either, but for face codes with flags 0x87, whose effect alone was not tried.

Real files after this rule (soft line ends equal to WP's): `eeb3` 123 of 123 (before 38), `dfca` 211 of 211
(before 127), `2ad3` 365 of 381 (before 364); their page counts are now those of WP's window.

