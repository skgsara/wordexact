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
