# 18 — Native Outline, Bullet, Counter and Note Encoding

Early wordexact versions stored outlines, bullets and counters as private codes `0xDC 0x50..=0x55`
and footnote options as `0xD4 0x60`. In live WP 8.1 (`xwp`) those files:

- hung at 99-100 % CPU when a bullet, outline item or counter was at the start of the document;
- lost the text after the item on save when it was in the middle of the document
  (the old `phase9_m2_longdoc.wpd` lost "Legal Outline Top" and "Bullet entry");
- showed every note reference as "11" and footnote options as `[Named Region>`.

This replaces the claim in [15](15-longdoc-legal-academic.md) that WP skips these codes cleanly:
they were only opened there, never edited and saved.

wordexact now writes WP's own codes. They were learned by letting real `xwp` create each feature,
save, and changing one setting at a time; numbering rules were then replayed over every outline
document of the pinned corpus (all computed numbers equal the numbers WP stored).

Layouts below give the bytes after the size word: `flags`, then (if `flags & 0x80`) the PID list,
then `nd` = the non-deletable area. Integers are little-endian. "Level" bytes are 0-based.

## 1. Outlines

| Code | Contents |
|---|---|
| `0xD3 0x0E` Outline define | flags `80`; 9 PIDs: `0x31` packet, then one paragraph style per level (0 = none); nd `hash:u16, method[8], flag:u8` |
| `0xD8 0x06` Paragraph number set | flags `00`; nd `count:u8, first level:u8, value:u16 * count` — the last number *already used*, so 0 restarts at 1 |
| `0xD4 0x32` Paragraph number on | flags `03`; nd `hash:u16, level:u8, 01` |
| `0xDA 0x0C` / `0xDA 0x0D` | number display on (flags `03`, nd `level:u8`) / off; the cached number stands between them |
| `0xD4 0x33` Paragraph number off | flags `03`, empty nd |

An item is `D4 32`, then for each displayed number `DA 0C` digits `DA 0D` with literal punctuation
between, then `D4 33`.

Rules observed in WP:

- One set of eight running numbers exists per document. `D4 32` adds 1 at its level and zeroes the
  deeper levels. **A new definition does not reset them**; only `D8 06` does. wordexact's
  "Outline define" therefore writes `D3 0E` followed by an all-zero `D8 06`.
- WP regenerates all item text from the *last definition before the item*. The hash inside the item
  is not used to choose another definition, so bullets cannot be mixed in as items of a second
  outline without redefining twice (see section 2).
- Without any definition WP uses its Paragraph outline and wraps items in paragraph styles, which
  adds a second indent. wordexact always writes a definition first.
- Flag bit `0x04` (`0x27`) keeps items as plain `[Para Num]` codes. Without it (`0x23`) WP wraps
  each item in a per-level paragraph style with its own indent.

Method bytes: `0` 1 2 3, `1` a b c, `2` A B C, `3` i ii iii, `4` I II III, `6` two digits (01 02).

### `0x31` Outline Style packet (index flags `09`)

| Offset | Field |
|---|---|
| 0 | `08 00`, then 8 paragraph-style PIDs (16 bytes) |
| 18 | flag byte (as above) |
| 19 | hash `u16` |
| 21 | method byte per level (8) |
| 29 | offset of the end of the name |
| 31 | 8 offsets (`u16`) of the level strings |
| 47 | name: UTF-16 with NUL plus a zero word, or a `u32` system ID stored twice (`AD` Paragraph .. `B3` Paragraph Numbers) |
| then | 8 NUL-terminated strings of WP characters (`char, set`), each number written as "one", e.g. `(a)`, `1.1.1.` |

The level strings are honoured by WP, so every wordexact preset shows the same markers as before.
wordexact's Legal keeps its trailing dot (`1.1.`); WP's built-in Legal has none.

## 2. Bullets

WP has no bullet code. A bullet is a paragraph style (`0x30` packet, kind 3) whose second On part is
the bullet character and a left indent. In the text: `DD 04`, `DD 05`, `DD 06`, bullet, `E0 30`,
`DD 07`; the end codes `DD 08`/`DD 09` are optional and WP adds them. wordexact uses styles named
"Bullet 1" to "Bullet 8"; promoting or demoting switches the style.

## 3. Counters

| Code | Contents |
|---|---|
| `0xD8 0x00` Set | flags `80`, PID of the `0x11` packet; nd `count:u8, first level:u8, value:u16 * count` |
| `0xDB 0x00` Increase / `0xDC 0x00` Decrease | flags `80`, PID; nd `level:u8` |
| `0xDA 0x00` / `0xDA 0x01` Display on / off | flags `83`, PID; nd `level:u8`; cached number between |

`0x11` packet (index flags `08`, 198 bytes): name UTF-16 at 0 (15 characters and NUL), level count at
32, method per level at 33, level names "Level N" at 42, 74, 106, 138, 170. A name of one unit
`0x81..=0x85` marks one of WP's caption counters.

Counters start at 1, and increasing a level sets the deeper levels to **1** (wordexact used 0).
"Increase and display" is `DB 00` followed by a display.

`0xDB 0x00` had been taken for a native merge `FIELD`; that decoding is removed.

## 4. Note references

Inside `D7 00`..`D7 01` (`D7 02`..`D7 03` for endnotes) WP expects the number wrapped in its system
style: `DD 0A` (flags `83`, PID of the style packet, nd `hash:u16, system number`) ..`DD 0B`. The
system number is `0x10` for footnotes and `0x11` for endnotes; the style packet has ID `0x90` / `0x91`.
Without the wrapper WP adds its own styled number beside ours, which gave "11".
For a document style that the user made, the number is `0xFF`. The hash must be the one in the style
packet: WP finds the style by it, and `0x0002` turned a bold style into numbered, indented text.

**The number is text between the number codes.** In WP's own files a reference is
`DA 0E` (11 bytes: `DA 0E 0B 00 03 01 00 00 0B 00 DA`), the digits as plain characters, `DA 0F`;
the note itself starts with the same three items (620 references and 779 notes in the corpus, all
of this form; a page number `DA 04` is 13 bytes long). wordexact used to write 13 bytes and no
digits; WP 8.1 then added "1", "2" on its next save, so the text of the file changed (seen in 6 of
33 files of the Phase 10 gate). Now `Document::renumber_notes` writes the digits whenever a note,
a set-number code, a numbering method or an endnote placement comes or goes, counting as the
layout does (start value, method, restart at an endnote placement). After that, WP's save of a
new document with two footnotes and an endnote leaves the text equal
(`scripts/gate_phase10_live.py --only 'notes|combo'`).

Not covered: footnotes that restart at 1 on each page keep the digits they have (the count
needs the layout), and an edit that does not touch a note leaves all digits alone, so a file
written by an older wordexact gets them only when a note is added or removed.

## 5. Footnote options

| Code | Contents |
|---|---|
| `0xD1 0x0E` Separator line | flags `80`, PID of a `0x42` line packet; nd `space above:u16, space below:u16, position:u8, length:u16, 0, 0` |
| `0xD1 0x07` Space between notes | nd `u16` (WPU) |
| `0xD1 0x0B` Restart on each page | nd `u8`; confirmed live: with 1 the note on page 2 is "1", with 0 it is "2" |

wordexact honours these codes in files made by WP as well. Space above and below and the line
position are not laid out yet.

## 6. Old wordexact files

`crates/wp-core/src/wpd/legacy.rs` converts `0xDC 0x50..=0x55`, private `0xD4 0x60`, `WEO1`/`WEC1`
packets and unwrapped note references while loading, in the text and in notes, headers and other
subdocuments. Saving therefore always writes the native form. Differences from the old display:

- a deeper counter level restarts at 1 instead of 0, as WP does;
- counter names are cut to 15 characters, WP's limit.

Headings of early versions lack the second pair of start codes (`DD 06`, `DD 07`), without which WP
can hang. They are completed on loading. A hang of WP on such a file was not reproduced here.

A file that already went through WP's own save may have lost text; that cannot be recovered.

## 7. Editing safety

WP needs both halves of these On/Off pairs: `0xDA`, `0xDD`, `0xD7` and `0xD4 0x32/0x33`. A single
Backspace after a bullet, number, counter or note used to delete one half, and `xwp` then hung on the
file. It also regenerates the contents of numbers and note references, dropping text typed inside.

- Backspace and Delete remove such a unit as a whole, as WP does.
- Typing or inserting while the cursor is inside a unit goes after it.
- Saving leaves out any half that is still alone, for example after deleting a range
  (`unpaired_expansion_codes`). None of the 1154 WP files read from the corpus and the WP 8.1
  installation contains such a half outside WP's own undo text (`0xF1`), so files from WP are
  written back unchanged. The check covers the main text, not subdocument packets.
- A block that covers part of such a unit covers all of it, for cutting, copying and deleting. Half
  a counter display pasted further down made WP treat all text between as the number and drop it.
  Saving also rejects number and note pairs with a paragraph end inside; no WP file has one.
- Codes refer to prefix packets by number, so text pasted from another document (or after an undo)
  brings its packets along: a bullet that pointed at a note packet crashed `xwp`. Packets already
  present under the same number stay shared; styles and counters are matched by name, and the
  document's own definition wins.
- Find and Replace skip generated numbers and bullets, and never match across a shown number.

### Paragraph styles belong to one paragraph

In 1154 WP files no `DD 04`..`DD 08` pair has a paragraph end in the text between, and no paragraph
has two styles. WP puts the paragraph's own Hard Return between `DD 08` and `DD 09`. One style around
several paragraphs made `xwp` hang (when it runs to the end of the document) or drop the last
character. Therefore:

- applying a paragraph style gives each selected paragraph its own codes and replaces a style that is
  already there, including a bullet (WP dropped a bullet nested in a heading);
- paragraph, page and outline setting codes at the start of the paragraph stay before the style. With
  an outline definition (`D3 0E`, `D8 06`) inside, WP dropped the last character or hung;
- saving splits a style that was stretched by editing.

While editing:

- Enter, a hard page or pasted paragraphs inside a heading: see section 10. A table in a heading ends
  the heading before it.
- WP keeps tabs, indents and fonts at the start of a heading between `DD 05` and `DD 06`. A break there
  leaves one heading without `DD 06`/`DD 07`; saving adds an empty pair (none of WP's own files that
  were checked lacks it).
- A bullet replaces the paragraph's style wherever the cursor stands in the paragraph.
- Backspace and Delete step over the end codes of a character style and of a bullet; deleting the start
  code of a style takes the style from the text. The codes that end columns are deleted together.
- Formatting applied from one table cell to another gets its own codes in each cell.

### The end of centred text: `0x88`

WP 8.1 writes the single byte `0x88` behind text that follows `[Hd Center on Marg]` (`E0 40`) or
`[Hd Flush Right]` (`E0 80`), in front of the line end or of the next such code. A macro that typed
a plain line, a centred line, a flush-right line and a line with all three gave

`Plain[HRt]` `E0 40` `mid` `88` `[HRt]` `E0 80` `right` `88` `[HRt]` `left` `E0 40` `mid` `88` `E0 80` `right` `88` `[HRt]`

and Reveal Codes showed `[Hd Center on Marg]mid[HRt]`, nothing for `0x88`. WP's converter `cvt`
writes the same byte for the "end of centring or alignment" code `0x83` of WP 5.1. In the corpus
it stands 10,156 times, mostly in front of `D0 04`, `D0 0A`, `E0 90` and `E0 91`.

A Heading 1 line is centred, so it ends with `0x88` too. After "old" was typed and deleted at the
end of such a line of a wordexact file, WP saved

`Name` `DD 08` `F3 0C` `F3 01` `DD 09` `F1 00` `F1 02` `old` `F1 03` `F1 01` `88` `D0 04` `XY`

that is: the text kept for undo stands behind the end codes of the style, then `0x88`, then the
Hard Return. wordexact now hides `0x88` in Reveal Codes, Backspace passes over it, and Delete
from the end of `Name` removes it together with the Hard Return, so one key joins the paragraphs
(test `one_key_joins_paragraphs_over_wp_undo_text_and_the_end_of_centred_text`).

**When WP writes it (2027-01-01).** Nineteen macros were played in live WP 8.1 and in
`wp-cli play-macro`, and the codes of the two saved files compared; eighteen are equal now, the
nineteenth (`X` typed at the end, saved at once) is explained below
(`C` = `E0 40`, `R` = `E0 80`, `~` = `0x88`, `|` = Hard Return):

| Keys | WP's codes |
|---|---|
| plain line, centred line, flush-right line, a line with both | `plain|` `Cmid~|` `Rright~|` `leftCmid~Rright~|` |
| Center at the start of a line with text, Enter | `C~|abc` |
| Flush Right, text, Hard Page | `Rmid~[HPg]` |
| Enter in the middle of centred `abcdef` | `Cabc~|def` |
| Enter before the last letter of `Cmid~|` | `Cmi~|d|`: the rest loses its mark |
| `X` typed at the end of `Cmid~|`, saved at once | `CmidX|`: the mark is gone |
| the same, then one cursor key, a Bold toggle, or text typed on another line | `CmidX~|`: the mark is back |
| `Y` typed behind the first letter of `Cab~|`, saved at once; the same, then a cursor key | `CYab|`; `CYab~|` |
| the same, then Enter | `CmidX~||` |
| Backspace at the end of `Cmid~|` | `Cmi~|` |
| Delete at the end of `plain|` in front of `Cmid~|` | `plainCmid~|` |
| Delete at the end of `Cmid~|` in front of `Rright~|` | `Cmid~Rright~|` |
| Delete at the end of `Cmid~|` in front of `plain|`; Backspace at the start of `last|` behind `Rright~|` | `Cmidplain~|`, `Rrightlast~|` |
| Delete on the centre code (Reveal Codes open) | `mid|`: its mark goes too |
| Backspace on the `R` of `leftCmid~Rright~|` | `leftCmidright~|` |
| Bold switched on inside centred text | `Ca[Bold On]b~|` |
| Flush Right, `a`, Center, `b`, Center, `c`, Enter | `RaCbCc~|`: no mark in front of a centre code behind flush-right text |
| Center, `a`, Center, `b`, Flush Right twice, `c`, Enter | `E0 42` `ab~` `E0 82` `c~|`: the second Center or Flush Right adds no code, it switches the dot leader of the first on |
| Center three times, Flush Right three times | `E0 40`, `E0 80` again |

So the mark is written by the key that ends the aligned text (a line end, or the next tab or
alignment code), and it always stands where that text ends.

**More cases (2027-01-01, third round).** 68 macros played in live WP 8.1 and with
`wp-cli play-macro` (`scripts/wp_code_probe.py --ours`); 67 give the same codes, the other
differs in something else (see the end of this section). `D` is a decimal tab (`E0 D0`):

| Keys | WP's codes |
|---|---|
| `D`, `12.50`, Enter | `D12~.50|`: in front of the first decimal character, none at the line end |
| `D`, `12`, Enter; `D`, `12`, `D`, `13`, Enter | `D12~|`; `D12~D13~|` |
| a decimal point typed between `1` and `2` of `D12~.50|` | `D1~.2.50|` |
| the decimal point deleted, a letter typed at the end | `D1250z~|` |
| `DecimalAlignmentCharacter (",")`, `D`, `1.5,6` | `D1.5~,6|` |
| a centre tab (`E0 50`), `mid`, Enter | `E0 50` `mid~|`: as the right tab |
| Flush Right, `right`, then a decimal tab and `1.5`, or a right tab and `15` twice | one mark, at the line end: text behind flush-right text stays flush right whatever codes come |
| a part of a line, or a line with its end, pasted into or behind centred text | the mark stands at the new end: `Cmid~|` and `oo` give `Cmidoo~|` |
| `ReplaceAll` in centred text or a number, also of the last letters, also taking or bringing the decimal point | as if it had been typed |
| Flush Right inserted at the end of `Cmid~|` | `Cmid~R~|`: the new code has its mark at once |
| two centred lines joined | `ConeCtwo~|`: no mark between two centre codes; between all other kinds there is one |
| any of them under centre or right justification | no mark at all; under full and all justification as always |
| an attribute switched at the end of `Cab~|`, or for a block that ends there | `Cab+c-~|`: its codes stand in front of the mark |

**A letter typed last.** A letter takes away the next mark behind it in the line, wherever in the
line it is typed: `X` in front of `aCmid~|` gives `XaCmid|`, `s` in the centred part of
`aCmid~Rrs~|` gives `aCmsidRrs~|`. The next cursor key, attribute or line end brings it back, a
save does not. Two kinds of mark stay: the one in front of a decimal character, and the marks of
a line whose alignment code was inserted after its end was there (`Cmid~Rr~|` in the table above;
also after the cursor was moved). wordexact keeps every mark in the text and leaves the one that
WP would not write out of the file (`mark_taken_by_typing`).

The code is `crates/wp-core/src/document/aligned_text.rs`; one function, `settle_aligned_text`,
puts the marks of a paragraph where they belong after every edit that can move them (also after
a style that centres a heading was applied or taken away). Tests
`crates/wp-core/tests/aligned_text_end.rs`. A mark in a paragraph without an alignment code, as
in table cells of WP's own files, is left alone.

One difference was seen that has nothing to do with the mark: pasting whole words into the middle
of a word, WP adds a space on both sides (`mi` + `foo` + `d` gives `mi foo`); wordexact does not.

### The Tab key (live WP 8.1, 2027-01-01)

`TabKey ()`, `Tab ()` and `TabInsert ()` write the same codes outside a table. In a table
`TabKey ()` goes to the next cell, and the other two write a tab or indent into the cell.

| Where | WP writes |
|---|---|
| at the start of a paragraph, also behind codes, tabs, indents and a decimal tab | `E0 11` |
| behind text in the first line of the paragraph (a space, a hard space and a centre code count as text) | `E0 30`, an indent |
| behind text in a later line | `E0 11` |
| the next stop is a centre, right or decimal stop | `E0 51`, `E0 91`, `E0 D1`, in both places |
| the next stop has a dot leader: left, centre, right, decimal | `E0 13`, `E0 53`, `E0 93`, `E0 D3` |
| where Underline is on (double underline does not count) | always a tab of the stop's kind, `E0 11` for a left stop |
| behind the last tab stop, where a stop at the right margin or beyond counts as none (the same in a cell and for stops of `TabSet`); behind flush-right text | nothing. An indent is not inserted there either, only the back tab of a hanging indent |
| at the left end of a later line, nothing in front of the first line | `E0 30` `E0 00` in front of the paragraph: a hanging indent |
| the same, tabs in front of the first line | every `E0 11` there becomes `E0 30` |
| the same, `E0 30` in front | `E0 30` `E0 00` is added behind it |
| the same, `E0 30` `E0 00` in front | another `E0 30` in front of the `E0 00` |
| the same, `a` and an indent in front of the text | another `E0 30` behind that indent |

With QuickCorrect on, the key also makes the first letter of the sentence in front of it a capital
(`kk`, Ctrl+Tab gives `Kk`, seen in live WP).

The first two rows are WP's QuickIndent. `Document::press_tab_key` does all of them; it is told
the line and the tab stop by `TabKeyPlace::of`, from the layout. The Tab key and Ctrl+Tab of the
window, `press_key tab` and `insert_tab` of `wp-cli json` and the three macro commands use it.
Macros now know the lines of the page (`MacroLayout`): `PosLineBeg`, `PosLineEnd`, `PosLineUp`
and `PosLineDown` go by lines as in WP, where they went by paragraphs before, and `EditPaste`
keeps the codes of the copied text.

QuickNumbers and QuickBullets (`1.` or `*` and a tab at the start of a paragraph) are in
[note 39](39-editing-selections.md), section 10.

### Attribute pairs (live WP 8.1, 2026-12-31)

Macros typed the text, toggled Bold with `AttributeAppearanceToggle (Bold!)`, with or without a
block made by `SelectMode (On!)`, and saved. The codes below are what WP wrote, without the text
it keeps for its own undo (`F1 00` .. `F1 01`).

| Case | Before | Action | WP's result |
|---|---|---|---|
| e2 | `[Bold On]aaa bbb ccc[Bold Off]` | cursor before `bbb`, toggle, type `X` | `[Bold On]aaa [Bold Off]X[Bold On]bbb ccc[Bold Off]` |
| e9 | as e2 | toggle, `X`, toggle, `Y` | `[Bold On]aaa [Bold Off]X[Bold On]Ybbb ccc[Bold Off]`: the second toggle steps over `[Bold On]` |
| e3 | `plain [Bold On]bold[Bold Off] more` | block over the line, toggle | `[Bold On]plain bold more[Bold Off]`: the inner pair is gone |
| e4 | as e3 | block `ain bo`, toggle | `pl[Bold On]ain bold[Bold Off] more`: no new Off code inside the bold word |
| e7 | as e3 | block `bold more`, toggle | `plain [Bold On]bold more[Bold Off]` |
| e5 | `[Bold On]aaa bbb ccc[Bold Off]` | block over the line, toggle | no Bold code left |
| e6 | as e5 | block `bbb`, toggle | `[Bold On]aaa [Bold Off]bbb[Bold On] ccc[Bold Off]` |
| nested | `[Bold On]aaaa [Bold On]bbbb[Bold Off] cccc[Bold Off] dddd` (written by wordexact) | open, save | `cccc` is drawn bold; WP saves the inner pair as `F2 8C` .. `F3 8C` (attribute byte with bit 7 set) |
| delete | `[Bold On]ab[Bold Off]cd[Bold On]ef[Bold Off]` | block `bcde`, `SelectDelete ()` | `[Bold On]a[Bold Off][Bold On]f[Bold Off]`: codes between stay |
| heading | Heading 1 over `Title words` | cursor after `Ti`, toggle, type `X` | see below |
| r2 | `[Bold On]aaa[Bold Off][Bold On]bbb[Bold Off]` | block `aaabbb`, toggle | no Bold code left |
| r3 | `plain [Und On]bold[Und Off] more` | block `bold`, toggle Underline | no Underline code left, no empty pair |
| r6 | `[Bold On]aaa bbb ccc[Bold Off]` | block `bbb`, toggle; block `bbb` again, toggle | the one pair again: `[Bold On]aaa bbb ccc[Bold Off]` |

So: a block gets the attribute unless all of its text has it already, and then loses it; codes of
the attribute inside the block go; a code is written at an edge of the block only where the state
changes there. A code of the attribute that stands directly at an edge of the block counts as
inside it (r2, r3, r6: a block made with the cursor keys ends between the last letter and the Off
code), so no pair without text stays behind. Pairs nest: an attribute stays on until every On code
has had its Off code.
`Document::toggle_attribute_over` and `toggle_attribute` follow this.

**Inside a word the whole word is toggled (2027-01-01).** With the cursor between two letters
and no block, `AttributeAppearanceToggle (Bold!)` and a typed `X` gave
`[Bold On]alXpha[Bold Off] beta gamma`; two toggles and `X` gave no code; in bold text the word
became `[Bold Off]beXta[Bold On]`. At the start or the end of a word the pair stands at the
cursor (`alpha [Bold On]X[Bold Off]beta`, `alpha[Bold On]X[Bold Off] beta`).
`Document::toggle_attribute` does the same.

The word runs from space to space and ends with its first and last letter (second review, ten
macros): the toggle made all of `ab,cd` bold in `ab,cd.` (the full stop stayed outside), all of
`ab/cd=ef`, `don't` and `well-known`, only `cd` of `(cd)`, and all of `abcdef` where `cd` was bold
before. With a comma or a full stop on one side of the cursor the pair stands at the cursor.

**Inside a heading (measured again on 2027-01-01).** Two cases, which differ in the style:

1. *A heading whose style is not WP's automatic one* (a Heading 1 written by wordexact; its style
   packet has the flag byte `0C` at offset 27). Bold toggled inside `Title` and `X` typed: WP wrote
   `[Bold Off]TiXtle[Bold On] words` into the text and left the style alone. It draws `TiXtle`
   without bold and `words` bold, also after the file was saved and opened again (pictures of
   the window, both). That is the form wordexact writes and how it draws it. The earlier entry
   in the list of defects, that WP draws such a pair bold, was not seen again in this form.
2. *WP's own Heading 1* (`StyleOn (Heading1Style!)`; Reveal Codes shows `Para Style: Auto
   Heading 1`; flag byte `57`). The same keys wrote no Bold code. WP changed the style:

   | Where | Before | After the toggle |
   |---|---|---|
   | packet `0x30` of the style | lengths `06 1F 11 06`, hash `66 7C` | lengths `06 22 11 03`, hash `FE AA`: `F3 0C` added behind `D4 0A` in the second begin part, taken out of the end part |
   | new packet `0x7B` | | a copy of the packet as it was (hash `66 7C`) |
   | at the cursor | | `D4 54` with flags `80` and two packet numbers: the style and the `0x7B` packet |
   | codes of the heading | `DD 04` `F2 0C` `F2 01` `DD 05` `DD 06` `E0 40` `D4 0A` `DD 07` .. `DD 08` `D4 0B` `8C` `88` `D0 04` `8C` `F3 0C` `F3 01` `DD 09` | the same with hash `FE AA`, `F3 0C` in front of `DD 07` and only `F3 01` in the end codes |

   In the window every Heading 1 loses bold at once. The other headings get the new codes in
   the file when WP formats them (after the cursor was moved through the document all had
   them; saved at once, the second heading still had the old codes and the old hash).
   Reveal Codes shows nothing for `D4 54`.

   **The change does not survive.** The saved file was opened again in WP (in a new session,
   and also in the same one): both headings are bold, and WP's next save has the style packet
   equal to the `0x7B` packet again (hash `66 7C`) and the old codes in every heading; `D4 54`
   and the `0x7B` packet stay. So WP 8.1 for Linux undoes its own automatic update on opening.

   `D4 54` is not special to headings: two corpus files (`fb5f..`, `f3e4..`) hold it for the
   document's initial style (kind `01`), with `0x7B` packets of earlier forms of that style.
   There WP's save keeps the style packet as it is and drops the `D4 54` codes.

What wordexact does:

- `D4 54` shows nothing and is no place for the cursor.
- `Document::refresh_styles` does what WP does on opening: for a `D4 54` that names one of
  WP's own paragraph styles and a `0x7B` packet of the same style with other contents, the
  style packet gets the contents of the `0x7B` packet (the one with the lowest number if there
  are several; two toggles in a row were not tried) and every paragraph of the style gets its
  codes anew. On the file above it gives WP's own second save, code for code. The desktop
  program calls it when it opens a file, `wp-cli layout` before it lays out, and `wp-cli json`
  has `refresh_styles`; plain loading does not, so an unedited save is still the file as it was.
- Style codes whose hash differs from the packet's *without* a `D4 54` are left alone: three
  corpus files have such codes (63 in all), and writing them anew from the packet moved their
  lines away from WP's (`8256..` from 2 pages, as in WP, to 3).
- **Writing the update in WP's form (third round, 2027-01-01).** `Document::switch_in_automatic_style`
  does what WP does, and the macro commands for attributes use it: for paragraph styles whose
  flag byte has bit `40`, with the cursor in such a paragraph or a block inside one. The rules,
  from 30 macros in live WP (bold, italics, underline, sizes, positions; headings 1 to 5; twice
  the same; a block; the end of the heading):
  - the new code goes to the end of the second begin part, or of the first if the second is
    empty. If the opposite code of the same attribute stands in that part, it goes instead and
    no new one comes (Heading 4, bold: `F2 0C` is taken out);
  - the second end part gets an Off code for every attribute that is on at the end of the begin
    parts, in the order in which they came on; other codes in it stay behind these;
  - a size goes off before another one comes on, as a change of its own with its own `D4 54`;
  - each change adds a `0x7B` packet (index flags `0B`, use count 2) with the form before it.

  15 cases on files of WP give the same codes and the same packets, but for the hash. WP opened
  three of the files and treated them as its own: it went back to the old style.
  The hash is a checksum over the codes: each byte is added after the sum was turned left by one
  bit (shown by 20 styles that differ in one byte), but what WP starts with and adds at the end
  was not found. WP does not check it: a file with another number in all places is opened
  in the same way. wordexact writes the same kind of sum, and WP's own number for a form that is
  in the file already.
- **The window does the same** since the owner decided it on 2027-01-01 (before, it wrote the Off/On
  pair of case 1). So the change is lost on the next opening, as in WP. Taking the `D4 54` codes out
  of the file does not help: WP 8.1 goes back to the old form all the same. QuickFormat and the Font
  dialog still write codes into the text; what WP does there was not tried.

Rules that keep Off/On pairs whole, which files can hold (tests `style_edits.rs`, `attr_fuzz.rs`):

- The codes inside a style's begin and end codes are never taken as the partner of a code in the
  text, nor are codes in WP's undo text.
- Deleting one half of an Off/On pair in a styled paragraph deletes the other half.
- Enter inside such a pair closes it in the first paragraph and opens it again in the second.
- When the style goes or another one is applied, when paragraphs are joined, and after a paste,
  an Off code that no On code precedes is removed together with the On code that followed it.

Random-edit check (`cargo test -p wp-core --test attr_fuzz`, see its header for the settings):
20,000 sessions of 60 edits with headings and without paste gave no unpaired code and no changed
style code. With copy and paste of random ranges, 2 of 8,000 sessions ended with an Off code
without On. In both, Backspace or Delete first joined two paragraphs that each had a style and
left both styles in one paragraph (`[end of Heading 2][start of Heading 1]` with no line end
between); the paste into that paragraph then went wrong.

### Joining two paragraphs with styles (live WP 8.1, 2027-01-01)

A file with `One` as Heading 1, `Two` as Heading 2 and a plain line was opened in WP and one
key pressed by a macro; the codes below are WP's save, without its undo text.

| Key | WP's result |
|---|---|
| `DeleteCharNext` at the end of `One` (Reveal Codes closed or open) | `[Heading 1 begin]One[Heading 1 end]` `88` `Two[HRt]`: every code of Heading 2 is gone, begin and end |
| `DeleteCharPrevious` at the start of `Two`, Reveal Codes closed | the same |
| the same with Reveal Codes open | the Hard Return stays; the style of `Two` is gone (`..[HRt]Two[HRt]`) |
| `DeleteCharNext` at the end of Heading 1 `One`, plain text behind | `[Heading 1 begin]One[Heading 1 end]` `88` `plain[HRt]` |
| `DeleteCharNext` at the end of `plain`, Heading 2 `Two` behind; `DeleteCharPrevious` at the start of `Two` | `plainTwo`: no style code left |

So the paragraph that is joined to another loses its style, and the one in front keeps its own.
WP left the joined text behind the end codes of the first style, because that file had the Hard
Return behind the end codes, the form wordexact wrote then. With the Hard Return inside them, as in
WP's own files and now in wordexact's too, the joined text is in the heading (section 10).

`Document::unstyle_joined_paragraph_at` does this after Delete, Backspace, the deletion of a
block and a paste: a second paragraph style in one paragraph is taken out, begin and end codes,
and with it the Off/On pairs that only made sense inside it. The random-edit check now also
fails when a paragraph has two styles. Three runs of 20,000 sessions of 60 edits with copy and
paste (`WE_ATTR_SESSIONS=20000`, seeds 1, 7 and 23) ended without a failure.

## 8. Live verification

Each document was opened in `xwp`, its CPU use sampled, text typed at the start, after moving the
cursor over the first items and at the end, saved with Ctrl+S, and the saved text compared.

| Case | Result |
|---|---|
| Bullets: at start, mid-line, five in a row, four levels | CPU <= 0.06 %, saved, all text kept |
| Outline items: no definition, mid-line, two outlines with a bullet between, five presets | same |
| Counters: at start, mid-line, two levels, set, decrease, undefined counter | same |
| Notes: "1" and "2" shown; at start, two in a row, with options | same |
| `phase9_m2_longdoc.wpd` (rebuilt) and the old one re-saved by wordexact | same |
| Old bullet, item, define, counter, note and option files re-saved by wordexact | same |
| One Backspace after a bullet, number, counter or note; typing inside each | same (7 of 8 one-Backspace files hung at 100 % before) |
| Files saved by `xwp`, edited and saved by wordexact, opened again | same |
| Remaining private codes `0xDB 0x40..=0x9B` (links, marks, lists, cross references, subdocument links, boxes, charts, equations, floating cells, table formulas, merge), after text and at document start | no hang, no text lost |

The remaining `0xDB` codes are shown as `[Unknown]` by WP in old files until wordexact has saved
them again; new files do not hold them ([23](23-native-graphics.md) to [26](26-native-refs.md)).

`python3 scripts/gate_phase11_unknown.py` repeats this for 27 documents, one per feature family:
it opens each in `xwp` with Reveal Codes on, looks for the `[Unknown]` chip on the screen and
compares the codes and packets of WP's saved file with those of the file it opened. The picture
of the chip is taken from the run itself (a file with the undefined code `DB 7F`), so none is
kept in the repository. Run of 2026-12-31: 27 of 27 passed; the two old fixtures
`phase9_m3_old_boxes.wpd` and `legacy_reference_codes.wpd`, given by name, fail with 7 and 8
chips on one screen, as they must.

Since 2027-01-01 the script also looks inside the texts that WP keeps outside the document
text. For each of them WP is started once more, and after the save the macro goes on with
WP's own command for editing it: `FootnoteEdit (n)`, `EndnoteEdit (n)`, `HeaderA (Edit!)` (and
`HeaderB`, `FooterA`, `FooterB`, `WatermarkA`, `WatermarkB`), `BoxEdit (n)` with
`BoxContentEdit ()` for a box with text, `PosDocBottom ()` with `CommentEdit ()` for a comment.
The Reveal Codes window of that editing window is then read like that of the document. The run
is only counted when WP's window differs from the one that shows the document, so a command
that does nothing cannot pass. The detector is tried there too: a file with the undefined
code at the end of its footnote must show no chip in the text and one in the footnote window
(the first attempt showed none, because the length of the text inside the packet had not been
raised; that is how the check proved itself). Table cells are part of the document text.
Run of 2027-01-01: 27 of 27 documents passed, 6 subdocuments opened (a footnote, an endnote,
Header A, Watermark A, a text box, a comment), none with a chip. More than five
notes or boxes of one document are not opened.

Captions, equations and Delay codes were added later the same day. `BoxEdit (n)` with
`BoxCaptionEdit ()` opens a caption. For an equation `BoxContentEdit ()` opens WP's equation
editor, which has no Reveal Codes: there the macro types `+z`, closes the editor and the box
(`Close (Yes!)`, `BoxEnd (Save!)`), and the source in the saved file must be the old one with
`+z` in front. No macro command opens the codes of a Delay code that is already there; two
clicks on its `[Delay]` chip do, and the chip is found by a picture taken from a probe file of
the run. The detector proves itself in a caption and in a Delay code too. Two documents were
added: `captions` (a text box and an equation with captions) and `delay` (margins,
justification, hyphenation and centred page, delayed by one page). Run: 29 of 29 documents
passed, 15 parts opened (6 as before, 4 captions, 1 more text box, 3 equations, the Delay
code), no chip, 4.5 minutes with two WP programs side by side (`--jobs`).

## 9. The heading that is being typed (2027-01-01)

Live WP 8.1, `StyleOn (Heading1Style!)`, then the file saved at once. `DD 04` .. `DD 07` are the
start codes, `DD 08` .. `DD 09` the end codes, `|` a paragraph end:

| Keys | WP's file |
|---|---|
| nothing, or `Title` | start codes, `Title`, end of the file: **no end codes** |
| `Title`, Enter, `Body` | start codes, `Title`, `DD 08` .. `DD 09` with the Hard Return inside, `Body` |
| the first file opened again, `Title`, Enter, `Body` | the same |
| `Title`, `StyleOff ()`, `b` | start codes, `Titleb`: `StyleOff` changes nothing |
| a heading typed into a table cell | end codes with the cell code `D0 0A` or row code `D0 0B` inside |

So only the last paragraph of a file can lack the end codes. The start codes of Heading 1 to 5
hold the mark for the table of contents, `D4 0A`, and its other half `D4 0B` stands in the end
codes. wordexact took the single `D4 0A` for one half of a broken pair and left it out when it
saved: a plain open and save lost 13 bytes. Now a list mark in the start codes of a style that
has no end codes is kept (`unpaired_expansion_codes`), and the first paragraph end that is
inserted into such a style writes the end codes of the style packet, as WP does
(`finish_paragraph_style`). Checks: 18 files made with live WP, six of them with such a heading,
are equal byte for byte after open and save (five were not before); WP opened, edited and saved
the file in which wordexact had completed the heading; test
`a_heading_without_end_codes_keeps_its_contents_mark` with synthetic bytes.

`scripts/wp_code_probe.py` is the tool used here: it plays many small macros in one WP session
(about five seconds for six) and prints the codes of the saved files, with `--ours` next to
those of `wp-cli play-macro`.

## 10. Headings in WP's own form (review of 2027-01-01)

Measured with `scripts/wp_code_probe.py`, 50 cases about headings and styles, all with Reveal Codes
closed.

**The codes of the five headings**, now the same in wordexact (`ensure_builtin_heading_style`; it wrote
Heading 3 as Large without bold, left out the indent of 4 and 5, and the contents mark of all):

| Heading | First start part | Second start part | First end part | Second end part | Flags |
|---|---|---|---|---|---|
| 1 | bold, very large | centre (`E0 40`), `D4 0A` | `D4 0B` | the attributes off | `57` |
| 2 | bold, large, `D4 0A` | | `D4 0B` | the attributes off | `57` |
| 3 | bold, `D4 0A` | | `D4 0B` | bold off | `57` |
| 4 | | indent (`E0 30`), bold, `D4 0A` | `D4 0B` | bold off | `5F` |
| 5 | | indent, italics, `D4 0A` | `D4 0B` | italics off | `5F` |

**The Hard Return stands in the end codes:** `DD 08`, first end part, `8C`, (`88`), the return or hard
page, `8C`, second end part, `DD 09`. wordexact wrote it behind `DD 09`. WP read that, but
then worked differently in such a paragraph. Now `hold_returns` brings the end codes into WP's form after
every edit that makes them. In a table cell WP does the same with the cell code; wordexact leaves the
cell code outside.

**Enter.** Bit `08` of the flag byte says whether the style goes on behind Enter. It is set in
Heading 4 and 5 and in styles made with `StyleCreate`.

| Keys | Heading 1 to 3 | Heading 4, 5 and styles of the user |
|---|---|---|
| Enter or a hard page in the middle of `abcd` | `{ab}`, then `cd` plain | `{ab}`, `{cd}` |
| Enter twice there | `{ab}`, empty, `cd` | `{ab}`, empty without style, `{cd}` |
| Enter at the end | the next line is plain | the next line has the style |
| Enter at the start, or in an empty heading | an empty line in front, the heading moves down | the same |

(An earlier version of this page said that every Enter makes two headings.) Paragraphs pasted into
the middle leave the text behind them plain in WP, also in Heading 4; wordexact gives it the style there
if the style goes on.

**Joining.** Delete at the end of a heading, Backspace at the start of the line behind it, and a block
deleted over the line end take the next line into the heading, `{abcdef}`, whatever style it had.

**Faults this showed in files of WP's**, all repaired, tests in `style_edits.rs`:

- In the heading without end codes at the end of a file, Enter in the middle put the rest of the
  line in front of the cursor, a table got the end codes inside its definition, and a pasted
  paragraph left a heading without an end.
- A style applied to the line behind a heading was applied to that heading too.
- A style applied in the empty first cell of a table went around the table's definition.
- Deleting the start of a heading, or joining it to plain text, left its end codes behind.
- A table made inside a heading leaves the rest of the line behind it with end codes but no start codes in
  WP's file. Their `D4 0B` was dropped by a plain open and save (17 bytes).
- A copy of a part of a heading took half of the contents mark along, and the save then dropped the
  other half from the style.

Not built: Justification, Font, FontSize and LineSpacing inside a heading of WP's own also change the
automatic style (the code goes to the end of the first start part, its opposite into the second end
part, and `D4 54` to the cursor). WP drops that on the next opening, like the attributes: four
files of WP's own, opened and saved again by WP, had the old styles back.

## 11. Cursor and delete keys (review of 2027-01-01)

Typed in live WP 8.1 and played as macros, in `ab`, bold `cd`, `ef`:

- With Reveal Codes closed codes are no places. Right passes the codes in front of the next letter
  and that letter; Left passes a letter and the codes in front of it. So the cursor is always right
  behind a letter. Delete and Backspace take the next letter on their side and leave the codes, also an
  empty pair.
- With Reveal Codes open each code is a place, and the two keys delete codes.

`move_by_character` and `step_to_letter` do this for the window and the macro commands. Tests
`crates/wp-core/tests/cursor_keys.rs`. Not done: with `SelectMode (On!)` Enter, Tab and other codes
leave the block alone in WP (the next letter replaces it); wordexact deletes the block.
