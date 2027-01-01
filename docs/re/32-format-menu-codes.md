# Codes of the Format menu, read from live WP 8.1

Made on 2026-12-31: each command was run in the live program (`xwp` in Docker against `Xvfb`), the
document was saved and the bytes were read. wordexact already read most of these codes and laid
them out; this note is about writing them, and about what the commands do with the cursor.

Every code below is a variable-length code: group, subgroup, size (2 bytes), flags, the size of the
data that cannot be deleted (2 bytes), that data, further data, the size again and the group again.
In all of them the first data is the new value and the further data the value in force before.

## Written by wordexact (checked in both directions)

| Command | Code | New value | Old value |
|---|---|---|---|
| Line > Height | `D3 00` | height in WPU, 2 bytes; `0` is Auto | the same |
| Page > Force Page | `D3 13` | 1 byte: `0` Current Page Even, `1` Current Page Odd, `2` New Page | none |
| Typesetting > Word/Letter Spacing | `D4 23` | letterspacing, then word spacing, 2 bytes each | the same |
| Paragraph > Format, Spacing Between Paragraphs | `D3 0A` | lines in 1/65536, 4 bytes | the same |
| Paragraph > Format, First Line Indent | `D3 0B` | WPU, 2 bytes | the same |
| Paragraph > Format, Left Margin Adjustment | `D3 0C` | WPU, 2 bytes | the same |
| Paragraph > Format, Right Margin Adjustment | `D3 0D` | WPU, 2 bytes | the same |

Examples from WP's files:

```
D3 00 0E 00 00 02 00 58 02 00 00 0E 00 D3          Line Height fixed 0.5" (600 WPU), was Auto
D3 00 0E 00 00 02 00 00 00 58 02 0E 00 D3          back to Auto
D3 13 0B 00 00 01 00 01 0B 00 D3                   Force: Current Page Odd
D4 23 12 00 00 04 00 78 00 96 00 64 00 64 00 12 00 D4   letterspacing 120%, word spacing 150%
D3 0A 12 00 00 04 00 00 00 02 00 00 00 01 00 12 00 D3   spacing between paragraphs 2, was 1
D3 0B 0E 00 00 02 00 58 02 00 00 0E 00 D3          first line indent 0.5"
D3 0C 0E 00 00 02 00 84 03 00 00 0E 00 D3          left margin adjustment 0.75"
D3 0D 0E 00 00 02 00 2C 01 00 00 0E 00 D3          right margin adjustment 0.25"
```

Word and letter spacing values: `0` is Normal, `100` is WordPerfect Optimal (the default), any other
number is that percent of optimal. Seen: both Normal `00 00 00 00`; both Optimal `64 00 64 00`;
word Normal with letter Optimal `64 00 00 00`.

Where WP puts the code, with the cursor in the middle of a paragraph:

- Line Height, Paragraph Format and Force Page go to the start of the paragraph.
- Word/Letter Spacing stays at the cursor.
- After Force Page: New Page, WP's saved file has a `D0 1C` page break (`[THPg]` in Reveal Codes) in
  front of the `[Force]` code. That break is made by WP's formatter; wordexact does not write it.

Paragraph Format wrote its four codes in the order Spacing, First Line Indent, Left, Right when all
four fields were changed.

Names in WP's Reveal Codes: `Ln Height`, `Force`, `Wrd/Ltr Spacing`, `Para Spacing`, `First Ln Ind`,
`Lft Mar Adj`, `Rgt Mar Adj`, `Ln Num`.

The code is in `crates/wp-core/src/format_codes.rs`; its first test compares with the bytes above.
`scripts/test_phase14_gui_xvfb.py` (check `format`) runs the four dialogs in wp-gui and looks for
the same bytes in the saved file. That file was opened in live WP: Reveal Codes showed
`[Ln Height][First Ln Ind][Lft Mar Adj]` at the start of the second paragraph, `[Wrd/Ltr Spacing]`
at its end and `[Force]` before the third, the second paragraph stood indented with the taller
line, and WP saved the file again with the codes unchanged.

Not checked: a negative First Line Indent (the field of WP's dialog did not take the typed minus
sign under `xdotool`); wordexact writes it as a signed number, as its reader has always read it.

## Paragraph Border/Fill (`D3 0F`), written since 2027-01-01

Format > Paragraph > Border/Fill opens "Paragraph Border": Border Options (Border Style with a
sample button and a list, Customize Style...), Fill Options (Fill Style, Foreground, Background),
the check box "Apply border to current paragraph only" (on when the dialog opens), a sample page,
and the buttons Off, OK, Cancel, Help.

The code names two packets: the border (`0x44`) and the fill (`0x43`), 0 for none.

```
D3 0F 35 00 80 02 05 00 00 00 12 00 <14 x 00> 02 00 00 00 | 00 00 90 05 E0 00 <14 x 00> | 35 00 D3
      border 5, no fill, check box off: from this paragraph on
D3 0F 35 00 87 02 05 00 07 00 12 00 <14 x 00> 02 00 00 00 | 00 00 90 05 E0 00 <14 x 00> | 35 00 D3
      border 5, fill 7, check box on: this paragraph only
D3 0F 40 00 86 02 00 00 00 00 19 00 <14 x 00> 02 00 00 00 1A 00 00 00 1A 00 00 |
      02 00 D2 06 22 02 31 00 31 00 31 00 31 00 21 00 00 00 00 00 85 00 00 00 | 40 00 D3
      the end of a border for one paragraph, at the start of the next paragraph
D3 0F 35 00 80 02 00 00 00 00 12 00 ...                      the Off button
```

The flags byte tells the forms apart: `80` from here on (or off, with both packets 0), `87` for one
paragraph, `86` its end. What follows the fixed 18 bytes is kept by WP's formatter: in an on code
the top of the paragraph and the height of its first line (`90 05` = 1424, `E0 00` = 224 WPU for
the second line of a page); in an end code 7 bytes that differed between two files with the same
text (`1A 00 00 00 1A 00 00`, `1D 00 00 00 B8 8E AC`) and the place and spaces of the frame.
wordexact writes zeros there. WP opened such a file, drew the frame and the fill as for its own
file, and wrote its own numbers into the codes when it saved (the 7 bytes stayed zero).

For the last paragraph of a document WP ends the paragraph itself: a file with the one paragraph
"Only para." and a border for it alone holds `87 ...`, the text, a hard return (`CC`) and the `86`
code. An `87` code that no `86` follows frames every paragraph behind it, in WP as in wordexact,
so `set_paragraph_border` writes the hard return and the end code too.

WP's own border styles are stored by a number, not by name. Read from files saved after choosing
each style in the list:

| Name in the list | Number | | Name in the list | Number |
|---|---:|---|---|---:|
| Single | -1 | | Thin/Thick 1 | -7 |
| Double | -2 | | Thick/Thin 1 | -8 |
| Dashed | -3 | | Button | -10 |
| Dotted | -4 | | Heavy | -13 |
| Thick | -5 | | Heavy Double | -14 |
| Extra Thick | -6 | | | |

Hairline, Shadow and Triple are stored by their names with their lines spelled out; they and the
other 16 entries of WP's list (Heavy Shadow, Thin Right/Left, Thin Top/Bottom, Thick Right/Left,
Thick Top/Bottom, Thin Bottom, Thick/Thin 2, Thin/Thick 2, Single Blue, Single Red, Single Green,
Cyan Mat, Gray Mat, Column All, Spacing Only, Column Between) are not offered by wordexact.

WP's "10% Fill" is a fill packet with black as foreground at 10 percent on white. wordexact writes
its fills as it does for boxes: a fill of one colour, here the shade of grey (5 to 100 percent).
WP shows it as a custom fill style. Foreground, Background and Customize Style are grey.

`Document::set_paragraph_border` and `paragraph_border_code` in `format_codes.rs`; check `borders`
of `scripts/test_phase14_gui_xvfb.py`.

## Make It Fit, written since 2027-01-01

The dialog: Pages (Current Number of Pages, Desired Number of Filled Pages) and Items to Adjust
(Left Margin, Right Margin, Top Margin, Bottom Margin, Font Size, Line Spacing; the last two are
on). For 70 one-line paragraphs in 12 point that filled two pages, fitted to one page, WP wrote
two codes at the start of the document, inside the codes of its initial style:

```
D4 1B 1F 00 80 01 01 00 08 00 E5 01 59 0C 01 00 E5 01 00 00 58 02 01 00 58 02 00 00 1F 00 D4
      font size 0x1E5 = 485/50 = 9.7 pt (was 0x258 = 12 pt)
D3 01 12 00 00 04 00 02 CF 00 00 00 00 01 00 12 00 D3
      line spacing 0xCF02/65536 = 0.8086 (was 1)
```

Both are the old value times the same factor, 0.8086. wordexact (`wp-core/src/fit.rs`) scales the
chosen items by one factor too and takes the factor nearest to 1 that gives the wanted number of
pages in its own layout; for the same text it came to 0.814 (9.76 pt). It writes the two codes in
front of the text with its existing writers (the line spacing code in its short form, without the
old value). WP opened the result as one page. How WP treats margins, and text with font sizes of
its own, was not looked at; wordexact scales the margins of the first page by the same factor
(never below 0.25") and leaves later font size codes alone.

## Other Codes (Ctrl+F6), written since 2027-01-01

The dialog has four framed lists of radio buttons, of which one is chosen, and the buttons
Insert, Cancel, Help. Each code was inserted between two letters in live WP and the file read:

| Entry of the dialog | WP wrote | wordexact |
|---|---|---|
| Left [Hd Left Tab] | `E0 10` (the Tab key writes `E0 11`) | written |
| Center [Hd Center Tab] | `E0 50` | written |
| Right [Hd Right Tab] | `E0 90` | written |
| Decimal [Hd Dec Tab] | `E0 D0` | written |
| the same four with dot leaders | `E0 12`, `E0 52`, `E0 92`, `E0 D2` | written |
| Hyphen [- Hyphen] | `84` | written |
| Hyphen Character - | `2D` | written |
| Soft Hyphen [- Soft Hyphen] | `82` | written |
| Hyphenation Soft Return [HyphSRt] | `86` | written |
| Cancel Hyphenation of Word [Cancel Hyph] | `90`, in front of the word | written |
| Hard Space [HSpace] | `81` | written |
| End Centering/Alignment [End Cntr/Align] | `89`, after centred text | written |
| Thousands Separator | `D4 01` with the character of the field and the one in force before | written |

WP's tab codes carry the position of the tab (`E0 10 0C 00 00 00 00 08 07 0C 00 E0`); wordexact
writes the tab codes of this dialog without it, as it always wrote the centre, right and decimal
tabs. Live WP opened a file with nine of the codes made through wordexact's dialog and named them
`[Hd Left Tab]`, `[Hd Center Tab]`, `[...Hd Right Tab]`, `[...Hd Dec Tab]` and `[- Hyphen]` in
Reveal Codes. Check `othercodes` of `scripts/test_phase14_gui_xvfb.py`.

The field of Thousands Separator holds the character in force (a comma). Inserting it unchanged
writes a code that WP drops when it saves; that is why an earlier try found nothing. With `.` in the
field WP wrote `D4 01 0E 00 00 02 00 2E 00 2C 00 0E 00 D4` (both with the radio button first and with the
field first). wordexact writes the two codes since 2027-01-01 (third round).

These codes, `D4 00` to `D4 03` and `D4 16`, hold the value in force before them. In WP's files one that
has no text behind it yet is replaced by the next of its kind, also over attribute codes, and there is
none that changes nothing (17 commands in four macros). wordexact does the same since the review of this
round; it wrote every one.

## Codes about gaps and alignment, laid out since 2027-01-01

Measured with macros (`UnderlineSpaces`, `UnderlineTabs`, `Kerning`, `ThousandsSeparator`,
`EndCenterOrAlignment`, `SoftHyphen`, `OverstrikeCreate`, `Advance`), with the places WP stores in
its alignment codes, with `scripts/wp_line_probe.py` and by comparing pictures of both windows.

**Underlined spaces and tabs** (`D4 02`, `D4 03`; new value, old value). Spaces are underlined
unless the code says no, tabs are not unless it says yes. "Tabs" are all gaps that codes make: tabs,
indents, and the room in front of centred and flush-right text. Both hold for double underline too.
On ten lines with every combination the two windows show the same underlines.

**Kern** (`D4 16`). No effect: lines of `AVAVAVAVAV`, `ToToToToTo` and `P.P.P.P.P.` are as wide with the
code as without in ITC Galliard, Caslon Openface and Roman-WP (WP's window, and the same strings in
its PostScript); other names tried fell back to one of these. wordexact sets nothing differently either.

**End Centering/Alignment** (`89`). The text in front of it is placed as if nothing followed; the
text behind it goes on from there. Checked for centred text, centre, right and decimal tabs. Behind
flush-right text there is no room left, so the next word goes to the next line; WP then removes
the code when it saves (`E0 80 some 88 CF aa bb`), which wordexact does not do.

**Center on Position** (`E0 48`) centres its text on the place where the code stands, over the text
in front of it (WP stores the centre, 2425 WPU behind `abcdefghij klm`).

**Flush right goes on to the end of the line.** Behind flush-right text WP ignores tabs,
indents and further alignment codes: it stores them as `E0 30 0A 00 40 00 00 0A 00 E0`, with flag bit
`40` and no place, and the line ends where `rightxx` without the indent ends. wordexact does the
same with and without the flag.

**Soft hyphens, Overstrike and Advance** do not end centred or aligned text. They did in
wordexact: `mid` `82` `dle` was centred on `mid` alone. Start of the centred line in WP with a soft
hyphen or a Hyphenation Soft Return inside: that of the plain word, 4646.

**`E0 C0`** stands in cells with the number type Accounting, behind the currency sign
(`$` `E0 C0` `4,500`, 9 times in two shipped templates): the sign stays at the left of the cell,
the number stands where the cell's numbers are. wordexact drew them together; now as in WP
(`balance.wpt`, compared in pictures). Outside a table WP 8.1 gave the first such code of a line no
width and the second the width of a tab; that is not followed.

**Advance** (`D4 04` to the side, `D4 05` up and down; mode, amount as `i16`). Bit 0 of the mode
says "from the edge of the paper". Measured with amounts of 600, -300, -600, 3000 and 4800 WPU
behind `thr` on the third line of a page:

- Up, Down and From Top of Page do not end the line: the text behind the code goes on where
  the text in front of it ends, only higher or lower, and the next line follows from that height
  (WP's window: `ee` 600 WPU below `thr`, `four` at 2472). wordexact began a new line at the left
  margin and a line too low; now the places of all lines are WP's.
- Left goes over the text in front, and From Left Edge also left of the margin. wordexact stopped
  at the margin.
- An amount that leads past the foot of the page: WP goes on to later pages in a way of its own; not
  followed. In headers, notes and table cells the codes have no effect here.

**Characters of numbers in tables.** `D4 00` (decimal alignment character) and `D4 01` also say how
calculated numbers are written, from their place in the text on: with `.` and `,` WP wrote
`2.469.134,00`, with a space `2 469 134.00`. They also say how typed numbers are read. wordexact
calculates the same way. One case differs: when `D4 01` is the first code of the document, WP
used neither code; with the two in the other order, or any text in front, both.

Tests: `crates/wp-core/tests/gap_codes.rs`. The page counts, line ends and texts of the 434 real
files are the same before and after this change.

## Overstrike and line numbering

**Overstrike** (`D4 29`), made with the characters `a/`:

```
D4 29 1A 00 00 06 00 61 00 2F 00 00 00 59 00 59 00 01 00 B5 00 2B 00 1A 00 D4
```

The data that cannot be deleted are the characters, two bytes each (character, character set),
ended by `00 00`. The ten bytes after it are what WP measured: the width of the code twice, `01 00`,
and the height above and below the baseline (89, 89, 1, 181, 43 for `a/` in 12 point Roman-WP; 189 for
`W.`, 56 for `il`, 178 for `MMM`, 100 for `a/_`). WP writes them again when it lays the text out, also
over zeros.

Layout, measured on 2027-01-01 with `x`, the code and `y` (line walk) and on screen: the code is as
wide as its widest character, and every character is centered in that room (the dot of `W.` stands
under the middle of the `W`). wordexact lays the code out this way in the text of the page
(`layout::overstrike_items`) and writes it with `Document::insert_overstrike` (`insert_overstrike` in
`wp-cli json`): WP 8.1 opens such a file, sets the lines as wordexact does and fills in its measures.
Not done: the menu command, the name in Reveal Codes (the code shows as `[Var:D429]`), overstrike in
table cells, headers and notes (the code takes no room there), and a line end inside the code.

**Line Numbering** (`D3 12`, `[Ln Num]`), switched on with the dialog's defaults:

```
D3 12 3D 00 80 01 00 00 19 00 86 E3 01 00 00 00 00 07 D0 02 01 00 01 00 00 58 02 00 00 00 00 00
00 00 64 00 00 00 00 00 16 D0 02 01 00 01 00 00 00 00 00 00 00 00 00 00 00 64 3D 00 D3
```

`D0 02` is 720 WPU, the 0.6" of "From Left Edge of Page"; `01 00 01 00` fit the starting number
and interval of 1. The rest is not decoded. wordexact draws no line numbers, so the command is
not offered.

The dialogs of these commands, as captured: Line Numbering has Turn Line Numbering On, Numbering
Method, Starting Line Number, First Printing Line Number, Numbering Interval, From Left Edge of
Page or Left of Margin, Restart Numbering on Each Page, Count Blank Lines, Number all Newspaper
Columns and Font. Overstrike has one field, Characters, and the buttons Previous and Next.
