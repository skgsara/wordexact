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
- saving splits a style that was stretched by editing, e.g. by Enter inside a heading.

While editing:

- Enter, a hard page or pasted paragraphs inside a heading give each paragraph its own codes at once.
  A table in a heading ends the heading before it.
- WP keeps tabs, indents and fonts at the start of a heading between `DD 05` and `DD 06`. A break there
  leaves one heading without `DD 06`/`DD 07`; saving adds an empty pair (none of WP's own files that
  were checked lacks it).
- A bullet replaces the paragraph's style wherever the cursor stands in the paragraph.
- Backspace and Delete step over the end codes of a character style and of a bullet; deleting the start
  code of a style takes the style from the text. The codes that end columns are deleted together.
- Formatting applied from one table cell to another gets its own codes in each cell.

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

The remaining `0xDB` codes are still shown as `[Unknown]` by WP.
