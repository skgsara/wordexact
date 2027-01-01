# 22. Real files: comparison with live WP 8.1, and what it showed

Phase 11, items 1 and 2. Reference: genuine WP 8.1 for Linux (`xwp` and its converter
`shbin10/cvt`) in Docker, under Xvfb.

## 1. Method

`scripts/compare_real_files.py` works in two steps.

* `oracle` obtains WP's view of a file once and caches it under the gitignored
  `reference/real_files/<set>/<sha256 prefix>/`:
  * `xwp.wpd`: the file opened in live `xwp` and saved as WP 6/7/8. A PerfectScript macro opens,
    pages through, counts and saves a whole batch in one session; a stalled or crashed session is
    recorded (with a screenshot), restarted, and the batch goes on. An interrupted run resumes.
  * `cvt.wpd`, `cvt.txt`: output of WP's converter. For the 286 legacy files this is the truth.
  * `meta.json`: status and page counts. `printed_pages`, when present, is the `%%Pages` count
    of WP's own PostScript output (see below).
* `compare` runs `wp-cli` on the original file and reports, as JSON and a table: import errors, text
  equal, page count equal, soft line ends with the same text on both sides, raw codes, missing graphics, merge codes and, for legacy files, the
  formatting codes in front of every letter compared with those in `cvt.wpd`.

The script reads both sides with its own small WP 6-8 reader, so an error in wordexact's reader
cannot hide itself. White space counts as one space. Dates and file names that WP updates when it
opens a file (`D4 20`, `D4 2E`) are compared as `<date>` and `<file>`. Text kept only for Undo
(`F1 00` .. `F1 01`) is ignored.

**Page counts.** The macro pages through the document; its count was wrong for some files (short
labels, very long files), so `printed_pages` is taken from WP's own PostScript: the step `printed` of the script (also the
end of `oracle`) prints every file that has no value yet with `scripts/wp_print_reference.py`
(recipe in [note 9](09-postscript-pdf-export.md), section 1) and stores the `%%Pages` count; 0
means WP printed nothing. A page count is accepted if it equals either number. The two WP numbers differ for 40 of 431 files.

**Limits.** 3 of the 434 files gave no `xwp.wpd` (two Macintosh files, and `c717ec51645d_449821.wp`, whose
stall was not investigated); its `cvt.wpd` exists and is used.

## 2. Results

Before = `main` when this work began, after = this work; both measured with the same script.

| Set | Files | Import errors | Text equal | Pages equal | Codes equal | Raw codes |
|---|---|---|---|---|---|---|
| legacy, before | 286 | 2 | 41 of 284 | 46 of 282 | 121,219 of 397,035 (30.5 %) | 0 (dropped) |
| legacy, after | 286 | 0 | 281 of 285 | 161 of 283 | 387,168 of 397,659 (97.4 %) | 17,683 |
| native, before | 49 | 0 | 31 | 26 | | 29,721 |
| native, after | 49 | 0 | 49 | 26 | | 27,422 |
| shipped, before | 99 | 0 | 48 | 86 | | 7,158 |
| shipped, after | 99 | 0 | 99 | 86 | | 6,988 |

This table is from phase 11. Page counts and equal soft line ends after the layout work of phase 13 are in
[27-line-breaking.md](27-line-breaking.md), section 8.

For native and shipped files the gain comes from leaving out Undo text (section 4).

"Codes equal" counts WP's codes that wordexact's import has in front of the same letter with the
same value.

The four legacy files whose text differs:

| File | Difference |
|---|---|
| `93c781cf8f4f_WP1.wpd` | Macintosh WP 1. `cvt` returns garbage; wordexact reads the words. |
| `3efd09e0b4ea_370562.wp`, `b216cd7f5fc3_778435.wp` | `cvt` loses one character that is in the source ("wentto", "Prevously"). |
| `1ff026964873_318891.wp` | Damaged source: a header code whose length does not fit. WP finds a header text in it, wordexact skips it. |

`812d181f1bef_WP3.wpd` (Macintosh WP 2) has no WP truth, WP 8.1 refuses it. wordexact imports
its text, bold, italic and line ends only.

Page counts still differ in many files. They depend on layout (graphics, table heights, font
metrics) and were not worked on here.

## 3. WP 5.x to WP 6-8, as WP's converter does it

Read off `cvt.wpd` for the corpus and, for characters, tabs and attributes, from probe files run through `cvt`.
Implemented in `crates/wp-core/src/wp5_import.rs`. WP 5.x variable codes are
`<code> <sub> <size> body <size> <sub> <code>` with size = body + 4. The closing subcode can be
wrong; WP ignores it.

| WP 5.x | WP 6-8 | Notes |
|---|---|---|
| `C0 ch set` | `F0 ch set` | characters moved in sets 1, 2, 5, 8, 9, 10, 13; table `MOVED_CHARACTERS`. Set 11 (kana) also moves, but irregularly, and is not translated |
| `C1 flags old(2) pos(2) ..` | `E0` | see below |
| `C2` | `E0 30`, bit 0: `E0 38` | indent; position in the last two words |
| `C3`/`C4 n` | `F2`/`F3 n` | an off without an on is dropped |
| `C5` | `D4 26`/`D4 27` | block protect |
| `90 92 93 94` | `BC`, `B4`, `86`, `86 BC` | |
| `99`, `9A` | `87`, `90` | |
| `A0 A9 AA AB AC AD` | `81`, `84`, `84 BC`, `84 BA`, `82`, `83 BC` | hard space, hyphens |
| `D0 01`, `D0 05` | `D2 00/01`, `D1 00/01` | margins: old pair, new pair; only the changed side is written |
| `D0 02` | `D3 01` | spacing 8.8 to 16.16, truncated to hundredths first |
| `D0 04` | `D3 04` | old tabs, then new tabs at 100, types at 180, base margin at 202 |
| `D0 06`, `D0 07` | `D3 05`, `D1 02` | justification, suppress |
| `D0 0B` | `D1 11` | paper: width, height |
| `D1 01` | `D4 1B`, `D4 1A` | font. 31-byte body: size at 28. 5.0: size at 1, rounded up to a whole point |
| `D3 04` | `D9 02`, `D8 02` | page number method and value |
| `D3 11` | `D4 1C` | language |
| `D5 00..03` | `D6 00..03` | header, footer; text from 18 |
| `D6 00`, `D6 01` | `D7 00`, `D7 02` | footnote text from 15 + 2 x byte 3 (pages it runs on to), endnote from 7 |
| `D7 00/01` | `D4 0A/0B`, from 20h `D4 0C/0D` | table of contents level, list number + 11h |
| `D7 07`, `D7 08` | `D5 0C` text `D5 0D`, `D4 08` | cross-reference (only kind 1, paragraph, was seen), target |
| `D0 0B` | `D1 11` | paper size: old form, then the new one from byte 95, height before width; nothing if both are equal |
| `D2 03`, `D2 04` | `D1 07`, `D1 08` before the next note | space between notes, if not 200 |
| `D8 00` | `D4 20` today's date `D4 21` | |
| `D9 05` | `D3 07`, `D3 0A` | extra leading as paragraph spacing: 1 + extra / line, line = (size + 100) / 3, for fixed-pitch fonts size / 3 (size in 1/50 pt) |
| `DB 00..03` | `DD` + packet 30h | style with the codes of the 5.x style packet |
| `D2 0B`, `DC`, `DD` | `D4 2A/2C/2B`, `D0 0A..` | tables |

Tab class from `C1` flags: high three bits 0: `10`, 2: `D0` (with bit 3 `90`), 3: `80`, 4 and 5:
`00`, 6: `48` (with bit 3 `50`), 7: `40`; `+2` for flag 10h (dot leader), `+1` for flag 02h.

Rules that are not one code for one code:

* WP 5.x does not count how often an attribute is on; `cvt` writes an Off for every On.
* The initial font and the binding offset come from the prefix: see [27-line-breaking.md](27-line-breaking.md).
* A page code (margins top/bottom, page numbering, header, footer) after the first text of a page
  becomes a Delay Codes function `D1 15`, `80 01 <pid> 04 00 00 00 01 00`, whose subdocument packet holds the code.
* A WP 5.x note or header goes on with the font, side margins and tabs in force where it stands; a
  WP 6-8 one starts from the document's initial ones. So `cvt` writes those that differ at the start
  of the packet, switches attributes off, and sets notes to single spacing.
* A note that starts with its bare number (`8D`) takes font and margins from where the Footnote Options
  code (`D2 03`) stands, or the document's initial ones, not from its own place. `cvt` moves these
  and the number into a system style (`DD 0A`, one packet for all notes); wordexact writes them
  in the note, which formats the same but shows differently in Reveal Codes.

The prefix: `cvt` writes 0 as the header's index pointer (bytes 14-15); the index then starts at 16.
Table cells have no inner block (`00 00` followed by the gates `80..`); spans in this form were not read before.

Not translated or different: graphics (`DF`, 2.x lines and boxes), blank lines between parallel column blocks (WP puts them into the column definition as
row spacing), `D3 0E`/`D8 06` paragraph number definitions, hyphenation zones of WP 4.2. Page numbers in text are
written as `DA 04/05`, where `cvt` writes `D4 40/41` for some, because wordexact shows only the former.

### WP 4.2

No header; codes from `C0` begin and end with the same byte. Probed code by code with `cvt`:

`02` page number, `81/82` justification on/off, `83/84` end of centring/alignment, `8A/8B` widow
control, `90/91` redline, `92/93` strikeout, `94/95` underline, `9D/9C` bold on/off (not `9E`),
`B2/B3` italic, `BC`/`BD` super-/subscript for one character, `9E/9F` hyphenation off/on, `A0`-`A6`, `A9`-`AE`
hard space, formulas, hyphens. `C0 ol or nl nr` margins in columns (120 WPU; right = 85 - nr - 1),
`C3 x pos old` centre, `C4` align, `CC x pos` indent, `D0 ol ot nl nt` form length in lines
(200 WPU) and text half lines, `F1` tabs, new bitmap at 52. `CB` (pitch and font) is ignored.

## 4. Raw codes in WP 6-8 files

Counts are functions in the 148 WP 6-8 files as saved again by WP 8.1 (native and shipped sets), with
the number of files. The name is what live WP shows in Reveal Codes. Found by putting the code,
with the prefix of a file that has it, between letters.

### Shown by WP

| Code | Reveal Codes | Count / files | Example |
|---|---|---|---|
| `D4 25` | Bookmark | 806 / 91 | `80 01 <pid> 00 00` |
| `D4 0A`, `D4 0B` | Mrk Txt ToC | 532 / 16 | `01 03 00 <level-1> 00 00`; off adds a length |
| `D4 0C`, `D4 0D` | Mrk Txt List | (imports) | `01 04 00 <30h+list> 00 00 00` |
| `D4 1C` | Lang | 484 / 8 | `00 02 00 'N' 'L' <old>` |
| `D4 26`, `D4 27` | Block Pro | 415 / 15 | `01 02 00 80 03` |
| `D4 32` | text of a paragraph number | 204 / 9 | `03 04 00 <pid> <level> 01` |
| `D4 20`, `D4 21` | Date | 30 / 28 | `83 01 <pid> 00 00`, then the text |
| `D4 22`, `D4 23` | Date Fmt, Wrd/Ltr Spacing | 4 / 4, 12 / 6 | `07 04 00 5B 00 64 00 ..` |
| `D4 2E` | Filename | 1 / 1 | |
| `D4 08`, `D5 0C` | Target, Ref Para | 4 / 1, (imports) | `80 01 <pid> 00 00`; `03 <len> name` |
| `D3 0A` | Para Spacing | 215 / 18 | `00 04 00 <16.16>` |
| `D3 0B`, `D3 0C`, `D3 0D` | First Ln Ind, Lft Mar Adj, Rgt Mar Adj | 139 / 2, 341 / 8, 24 / 1 | `.. 02 00 <WPU, signed>` |
| `D3 0E` | Outline | 134 / 12 | 8 or 9 style pids, then 20 bytes |
| `D3 0F`, `D1 10`, `D2 03` | Para, Pg, Col Border | 62 / 4, 58 / 11, 2 / 2 | border pid and offsets |
| `D3 08`, `D3 09` | Gen Txt | 8 / 8 | |
| `D3 13` | Force | 2 / 1 | force odd/even page |
| `D1 15` | Delay | 102 / 26 | `80 01 <pid> 04 00 .. <pages> 00` |
| `D1 18` | Pg Num Fmt | 50 / 24 | `80 01 <pid> ..` |
| `D9 02`, `D9 03`, `D8 07` | Pg Num Meth, Sec Pg Num Meth, Footnote Num Set | 11 / 6, 3 / 3, 1 / 1 | |
| `E0 90`, `E0 12` | Hd Right Tab, ...Hd Left Tab | 2,647 / 4, 875 / 5 | |
| `DD 04`-`DD 09` | Para Style | 805 / 46 | `82 01 <pid> ..` |

wordexact already decoded some of these. The others now have WP's name in Reveal Codes instead of
`[Var:....]`; they are kept unchanged in the file. Those that change lines and pages (`D3 0A` to `0D`,
`D3 0F`, `D3 13`, `D3 00` fixed line height, `D4 23`, `D1 0F` binding offset) now do so as in WP: see
[27-line-breaking.md](27-line-breaking.md).

### Not shown by WP

These show nothing in WP's Reveal Codes. wordexact still shows them as raw codes.

| Code | Count / files | Bytes | What is known |
|---|---|---|---|
| `D4 5F` | 6,027 / 93 | `00 06 00 03 00 00 00 00 01` | unknown |
| `E2 00` | 480 / 15 | `00 09 00 01`, margin pairs, `B0 04 28 23` | column positions of the line |
| `E2 01`, `E2 02` | 227 / 24, 481 / 26 | `00 00 00` | empty |
| `E2 0A` | 172 / 17 | `00 04 00 <pid> 00 00` | |
| `D1 16`, `D1 17` | 89 / 19 | `03 07 00 01 <pid> <2> 02 00`; `03 00 00` | begin and end of delayed codes that have come due; same pid as their `D1 15` |
| `D1 0F` | 28 / 10 | `00 03 00 <edge> <width>` | binding offset |
| `D1 13` | 23 / 8 | `00 01 00 <0/1>` | in front of a paper size |
| `D4 10` | 178 / 6 | `03 02 00 FF FF` | end of the visible part of a table row of fixed height; the text up to `8D` is hidden |
| `D0 14`, `D0 16` | 307 / 54 | as other line ends | soft line end after a hyphen; no space |
| `88` | 10,681 / 61 | | end of centred or aligned text |
| `9B`, `9C`, `BC`, `B0`, `8C`, `8D`, `A2`, `A3`, `90` | 238, 47, 350, 261, 1,574, 444, 5, 5, 3 | | |
| `F1 n id` | 4,152 / 74 | `F1 <0..3> <u16> F1` | Undo: 0..1 encloses deleted text, 2..3 inserted text |

`87` (140 / 25 files; WP 5.x `99`) is a dormant hard return, see [27-line-breaking.md](27-line-breaking.md).

`Document::plain_text` used to return text that is only kept for Undo ("desicred" for "desired").
It no longer does.

### Left to later work, counted

| Group | Count |
|---|---|
| Graphics `DF 00/01/02` (Box), `DF 03` (Graph Line) | native 148, shipped 63 boxes not shown; lines 137 / 34 files; 366 graphics codes in the legacy conversions |
| Merge `DE` | native 16, shipped 1,783: `56/57` GETSTRING, `8E/8F` VARIABLE, `19` REWRITE, `05` DATE, `0D` ENDRECORD |
| Table styles | no separate function; table definition `D4 2A` packets of type 42h |
