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

On 2027-01-02, with both sides counted as WP has them after opening the file (section 3, "First opening"), 387,599 of
392,932 codes of the legacy files are equal (98.6 %). All but about 290 of the others are in three files whose text differs, which count as
unequal as a whole.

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
| `1ff026964873_318891.wp` | Damaged source: a header code whose length does not fit. WP finds a header text in it, wordexact skips it. Further on a box code is cut off, and WP leaves out 5,900 bytes behind it. |

Looked at again on 2027-01-01; none of the four was changed. For the two files with a lost
character: the source has plain ASCII there (`and I went to the door`, `Previously stable`), no
code within 160 bytes, and no soft return in the paragraph. Live `xwp` shows the same loss as
`cvt` (its own saved file has `wentto` and `Prevously`). The lost byte is the 2,057th and the
2,678th after the last line end of the source, and stands 3,699 and 8,204 bytes into the text
that `cvt` wrote. No rule was found that would tell which character WP drops, so wordexact
keeps both characters: here it is right and WP is wrong.

**Date codes.** A Date code of a WP 5.x file (`D8 00`) becomes the date of the day of the
conversion, in WP's converter and in wordexact. Eight legacy files have one in their text, so
their letters, and with them every code behind the date, differed from WP's side on any other
day than the one on which `cvt.wpd` was written. `wp-cli convert` now takes `--fixed-date
YYYY-MM-DD` (`wp_core::set_import_date`), and `compare` passes the day on which the file's
`cvt.wpd` was written. With that, 388,387 of 397,659 codes are equal (380,941 when run a day
later without it); the result no longer depends on the day of the comparison. For the format
"two-digit year" WP 8.1 writes the year minus 1900 (`12/31/126` for 2026); wordexact writes `26`.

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
| `81`, `82` | `D3 05`: 1, 0 | justification on, off (WP 5.0) |
| `9E`, `9F` | `D3 06`: 0, 1 | hyphenation off, on |
| `D0 01`, `D0 05` | `D2 00/01`, `D1 00/01` | margins: old pair, new pair; of the side margins only the changed one is written, top and bottom both |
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
row spacing), hyphenation zones of WP 4.2. Page numbers in text are
written as `D4 40/41`, as `cvt` does (see [note 39](39-editing-selections.md), section 14).

### Found on 2027-01-02

- **Document Initial Codes** (packet 3) go into the initial style, with the font codes and the single bytes `81`,
  `82`, `8A`, `9E`, `9F` in them. The initial font packet keeps the first font of the list. Without Document Initial
  Codes the full justification of WP 5.x is a code of the text.
- **First opening.** `cvt` leaves the system styles without their codes and WP puts them in when it opens the
  file. It also drops attributes around nothing (597 of 597 places between codes), writes a return in front of
  codes that must begin a line, in headers, notes and boxes too, also behind a character box, and drops a `B4` in
  front of a return. Any other `B4` ends the page. `compare_real_files.py` now compares the codes as they
  are after this step; before, 1,900 of the differences came from it.
  Font codes between `DD 00` and `DD 01`, where the codes of a style are repeated, go if the style has none
  (391 of 413 in the converted files), and take the value of the style if it has (165 places in 7 files). Behind
  `DD 02` WP puts the codes of the style's end, the end of Block Protect (`D4 27`) among them.
- **Font descriptor** (`D4 1A`, packet `55`) from the 18 bytes about a WP 5.1 font, read from 90 variants run through
  `cvt`. Byte 8: `40` letters `C`, else `05` letters 1, `80` letters 8. Byte 9: `04`, `10`, `02`, `20`, `08` (in this order)
  letters 8 with class `15`, `11`, `14`, `16`, `10`; none of them letters 4. Byte 11: without `10` the font is
  fixed-pitch, `20` bold (with `08`, italic, only if the name says Bold). Family and pitch are known only for a font
  in the list of the file. Files of WP for Windows give the number of the font in the list also in codes of 28 bytes.
- **Footnote and endnote options** (`D2 03`, `D2 04`, new half; 40 documents run through `cvt`): word 2 space between
  notes (`D1 07`/`08`), word 4 amount to keep together (`D1 09`/`0A`), byte 6 flags, byte 7 how many characters the
  numbering has and from byte 8 these. Flags: low two bits 0 numbers, 1 characters, 2 letters (`D9 07`/`08`: `00 00`,
  `00 05` with the characters and room for twice as many plus two, `00 01`); `04` new numbers on each page (`D1 0B`);
  `08` the message (continued...) (`D1 0C`); `10` notes at the foot of the page (`D1 0D`: 0 with it, 1 without); bits
  5 and 6 the line above (`D1 0E`): none `C8 00 C8 00 00 60 09 00 00`, two inches `C0 00 C0 00 00 60 09 00 00`, from margin
  to margin the same with byte 4 = 1, continued 2. Endnotes have only the space, the amount and the numbering. `cvt`
  writes what changed since the last options code, in this order, where the code stands, not at the next note. A
  new number (`D3 02`, `D3 03`) is written at its place as well. Options in the definitions of styles are taken over
  after the initial codes, without a code for the change.
- **Format at the start of a note**: margins, font, spacing and attributes are those in force at the last options code of
  this kind of note (footnotes and endnotes apart), or the initial ones if there is none; not those at the note. An
  attribute that was on there is switched off as often as it is on at the note. Only the tabs and hyphenation are those of the note
  (24 documents run through `cvt`). A header takes the format of its own place.
- **Paragraph Number Definition** (`D2 02`): 24 bytes for eight levels (character before, number, character behind) and
  eight words of first numbers, in an old and a new half. `cvt` writes `D3 0E` with an outline style (packet `31`, one
  for each look, named `1`, `2`, ...) and `D8 06`. A level that begins with 0 is a WP character, its number and its set.
  In `82d6` the first `D8 06` has no `D3 0E` in front of it; not followed up.
- **Line numbering** (`D3 05`): `80` on, `40` leave empty lines out, `20` new numbers on each page. In `D3 12` bit 0 is on, bit
  1 a new start on each page, bit 2 count empty lines; the first number is 0 when it is off.
- **Newspaper columns**: the code that ends the last column (`0C`) is a hard page. `cvt` counts the columns by these
  codes and by page ends of WP's own (`0B`, `8C`).
- **Left edge of columns**: if the first column does not begin at the left margin, `cvt` writes the margin (`D2 00`) before the
  columns and the old one behind their end. It does nothing like that for the right edge.
- **Blank lines between parallel columns**: the spacing of a definition is the number of returns behind the end of the
  columns. If others begin before that end it keeps the number of the definition before it.

- **Tables of contents, lists, indexes** (`D7 02`, 25 files): first byte 0 to 4 a table of contents with so many
  levels plus one, `20` on a list (its number is the name), `30` on a section of a table of authorities, `10` the index; then a byte for each level, the place of the
  page number. In WP 6-8 `D3 16` with a packet `0B` and system styles `98`..`9F` of the entries. The text made
  from it, up to the byte `9B`, stands between `D3 08` and `D3 09`, and begins a line of its own. A section of authorities
  has the kind 3, one style (`A0`, a return in it if bit 4 of the byte is set) and `03`, `03` or `04` with dot leaders (bit
  1), `02` or `03` underlined (bit 0), and its number.
- **Line styles** (`D2 11`, new half from byte 27): width and shade of a single, double, dashed, dotted, thick and
  extra thick line. They hold for tables and boxes. Thick and extra thick lines have the style numbers -4 and -5.
- **Tables**: word 16 of the definition is the number of header rows; WP 6-8 marks each in the height of its row (`04`).
- **Boxes**: their text and their caption begin with the system styles `22` and `23`, as headers do with theirs.
- **Conditional End of Page** (`D9 01`) goes behind the line it stands in front of, whatever ends that line (`0A`, `0C`,
  `0D`, `8C`): WP 5.x counts from the next line, WP 6-8 from its own (15 documents run through `cvt`).
- **Leading after a hard return** (`D9 05`) becomes paragraph spacing: one plus the leading over the line height,
  the set one (`D0 00`) if there is one.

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

These show nothing in WP's Reveal Codes. Since 2027-01-01 wordexact hides them too
(`Token::is_unseen_mark`, `HiddenCodes`).

| Code | Count / files | Bytes | What is known |
|---|---|---|---|
| `D4 5F` | 6,027 / 93 | `00 06 00 03 00 00 00 00 01` | state of WP's checks while typing |
| `E2 00` | 480 / 15 | `00 09 00 01`, margin pairs, `B0 04 28 23` | column positions of the line |
| `E2 01`, `E2 02` | 227 / 24, 481 / 26 | `00 00 00` | empty; `E2 01` between a line end and a soft page, `E2 02` behind `[Block Pro]` |
| `E2 0A` | 172 / 17 | `00 04 00 <pid> 00 00` | between the codes of a `D1 16` run |
| `E2 04`, `E2 05`, `E2 08` | 4 each, 1 file | | |
| `D1 16`, `D1 17` | 89 / 19 | `03 07 00 01 <pid> <2> 02 00`; `03 00 00` | begin and end of delayed codes that have come due; same pid as their `D1 15`. Shown as one code, see below |
| `D1 0F` | 28 / 10 | `00 03 00 <edge> <width>` | binding offset |
| `D4 10`, `D4 11` | 178 / 6 | `03 02 00 FF FF` | end of the visible part of a table row of fixed height; the text up to `8D` is hidden |
| `D0 14`, `D0 16` | 307 / 54 | as other line ends | soft line end after a hyphen; no space |
| `88` | 10,681 / 61 | | end of centred or aligned text |
| `9B`, `9C` | 2,364 and 2,149 / 47 in the files as they came, 238 and 47 after WP's save | | `9C` word `9B`: a word WP's checks while typing have seen |
| `A2`, `A3` | 41 / 16 | | around a word in capitals (`NIST`, `CBM`, `USPS`) that the checks skip |
| `8C` | 1,570 / 39 | | on both sides of the Hard Return in the end codes of a paragraph style (`DD 08` `8C` `D0 04` `8C` `DD 09`) |
| `85`, `BC` | 26, 394 / 67 | | `85 BC`: hyphen and line end made by WP's hyphenation; `84 BC`: line end behind a hyphen |
| `B0`, `B3` | 261, 80 | | line ends of lines left empty beside a box or in columns, each behind an `E2 00` |
| `8D`, `8E` | 540, 377 / 20 | | around text WP does not show (row overflow, parameters of hidden merge codes) |
| `F1 n id` | 4,152 / 74 | `F1 <0..3> <u16> F1` | Undo: 0..1 encloses deleted text, 2..3 inserted text |

How these were checked in live WP 8.1 (2027-01-01; macros `FileOpen`, cursor commands, `Type`,
`DeleteCharNext`, `DeleteCharPrevious`, `FileSave`, and a picture of the Reveal Codes window):

- **Alone between letters** (`ab` code `cd`): WP's save has no `9B`, `9C`, `8C`, `BC`, `8D`, `8E`,
  `B3`, `85`, `A2`, `A3`, `E2 01/02/04/05/08`, `D4 10/11` any more. They are notes of the formatter
  and of the checks while typing, written anew where they apply. `87` and `B9` between letters
  come back as a Hard Return (`D0 04`).
- **In their place** (a paragraph of corpus file `8338..` with `advertising 9C costs, 9B then`, one
  of `3417..` with `door 85 BC gaans`, one of `2fc3..` with `( A2 NIST A3 )`): the save keeps them,
  and Reveal Codes shows `costs,◊then`, `doorgaans`, `(NIST)` with nothing between.
- **Cursor.** `PosCharPrevious` from the end, then `Type ("X")`: the X lands behind `costs,`, one key
  later between `costs` and the comma. There is no place at `9B`. The same with `ab 9C cd 9B ef`,
  `ab A2 CD A3 ef`, `ab 85 BC cd`, `abc 84 BC cd`.
- **Delete, Backspace.** `DeleteCharNext` in front of a mark takes the letter behind it,
  `DeleteCharPrevious` behind it the letter in front. After any of these edits WP's save has
  dropped the `9B`/`9C` of that paragraph.

wordexact does the same: `Document::move_cursor_left/right` pass them, Delete and Backspace take
what stands beside them. It does not drop `9B`/`9C` after an edit; WP does that itself on opening.

**Delayed codes that have come due.** On the page where a Delay code takes effect WP writes the
delayed codes into the text between `D1 16` and `D1 17` (with `E2 0A` between them). Reveal Codes
shows the whole run as one code, `[Delay Codes]`: in corpus file `44de..`, page 2 begins
`D0 09` `D1 16` `D1 00` `D1 01` `D2 00` `D2 01` `D1 17` `D1 02` `D0 09` and the window shows
`[HPg]` `[Delay Codes][Suppress][HPg]`. `DeleteCharPrevious` behind the code, or `DeleteCharNext`
in front of it, removed `D1 16` to `D1 17` with everything between and nothing else. wordexact
shows, steps over and deletes the run as one code (`Token::due_delay_codes`).

**Reveal Codes closed or open.** With Reveal Codes closed, WP's cursor keys pass every code that
has no width, and Delete and Backspace take the next letter: `ab[Undrln Tab]cd`, cursor behind
`ab`, `DeleteCharNext` removes `c`. With `RevealCodes (On!)` the same keys stop at the code and
remove it (checked for `D4 01/02/03/16`, `D3 07`, `D1 0C/13`, `E0 18/C0`). wordexact always
behaves as WP does with Reveal Codes open. That difference is not built.

### Named by WP, found on 2027-01-01

Each code was put between letters in a new file and the Reveal Codes window was read.

| Code | Reveal Codes | Bytes | Notes |
|---|---|---|---|
| `87` | Dorm HRt | | seen in corpus file `8330..` behind `[HRt-SPg]` |
| `D4 01` | Thousands Sep | `00 02 00 <new> 00 <old> 00` | dropped on saving when new = old |
| `D4 02` | Undrln Space | `00 01 00 <new> <old>` | dropped when new = old; 170 codes in 4 files, 167 of them `01 01` |
| `D4 03` | Undrln Tab | `00 01 00 <new> <old>` | same |
| `D3 07` | Leading Adj | `00 02 00 <i16>` | all 36 in the corpus are 0 |
| `D1 0C` | Footnote Cont Msg | `00 01 00 <0/1>` | |
| `D1 13` | Dbl-Sided Print | `00 01 00 <0/1>` | |
| `D4 16` | Kern | `00 01 00 <0/1>` | |
| `E0 18` | Hd Tbl Tab | as other tabs | the tab typed in a table cell; goes to the next stop, as here now |
| `E0 48` | Hd Center on Pos | | WP writes `88` behind its text |
| `E0 C0` | Hd Tab | | WP writes `88` behind its text |
| `F2 8C` .. `F3 8C` | Ignore: Bold (pointed chips) | attribute with bit 7 | an attribute switched on inside itself; `F2 85` alone comes back as `F2 05` |

wordexact shows these names. Since the third round of 2027-01-01 they have their effect on the
layout too ([note 32](32-format-menu-codes.md), "Codes about gaps and alignment"); `[Kern]` has none in WP either.

**The rest of the raw codes (2027-01-01, third round).** No code of the 434 real files is shown
raw any more (11 in the 49 corpus files, 12 in the 99 shipped and 182 in the 286 converted ones
before). Each code was put between two letters of a file, and the Reveal Codes window read:

| Code | Reveal Codes | What it is | Here |
|---|---|---|---|
| `00` | nothing | zeros in merge parameters, note numbers, Undo text | hidden |
| `83` | - Soft Hyphen | a soft hyphen that stood at a line end in a WP 5.x file; WP saves it as `82` | named, breaks a line as `82` does |
| `B4` | HPg | the page end WP 5.x put in, mostly in front of a Force Page code; WP saves it as `D0 1C` (`[THPg]`) or drops it there | named; ends the page, but not in front of Force Page, which does that itself |
| `B9` | THRt in front of a code that must stand at the start of a line, HRt between letters | the return WP puts in itself | named `THRt`; was laid out as a return already |
| `BA` | nothing | behind a hyphen that ended a line of a WP 5.x file | hidden |
| `D1 08` | Endnote Space | | named |
| `D2 00` with six bytes `new, x x x x` and flags `07` | Lft Mar (pointed chip), `[THRt]` in front | a margin that starts inside a paragraph | sets the margin |
| `D3 17` | Dropcap Definition | 47 bytes, three packets; the letter stands between `E2 05` and `E2 04` | named; the large letter is not drawn |
| `D4 05` | VAdv | see [note 32](32-format-menu-codes.md) | laid out |
| `D8 02` with the value 0 | Pg Num Set | the page number 0, and 1 for the next page (`?Page` in WP) | the same |
| `E1 00`, `E1 01` | nothing | around a long text in a table cell of one file | hidden |

The converter also wrote a wrong code: an Advance of a WP 5.x file has its direction in the first
byte (bit 0 from the edge of the paper, bit 1 to the side, bit 7: WP leaves the code out), and
Advance to the side became `D4 05` instead of `D4 04`. Figures of the whole comparison with what a
build contains, before and after this round: legacy text 281/285, pages 257/283, line ends 127,647
to 127,715 of 133,383, codes equal to WP's 388,387 to 388,421 of 397,659; WP 6-8 text 49/49, pages
47/49, line ends 19,802 of 20,306; shipped text 99/99, pages 97/99, line ends 294 of 404.

### The four converted files whose text differs (2027-01-01)

281 of 285 converted files have WP's text. In the other four the words that WP lacks stand in the
bytes of the old file, so the difference is a loss of WP's (its converter `cvt` and its window give
the same text):

| File | What WP does |
|---|---|
| `3efd09e0b4ea` (WP 5.1) | drops one character in five places: `wentto`, `knowof`, `Chif`, `stared`, `thestone`. The file has `went to`, `know of`, `Chief`, `started`, `the stone` |
| `b216cd7f5fc3` (WP 5.1) | the same once: `Prevously` for `Previously` |
| `1ff026964873` (WP 5.1) | behind the footer code at the start of the second copy of its text WP goes on 2,708 characters later, in the middle of a sentence (`XXCharge was not adopted`), writes `..` behind 37 paragraphs from there on and leaves out the last page (`CERTIFICATE OF SERVICE`) |
| `93c781cf8f4f` (WP 4.2 or the first Mac version, no file header) | does not know the format and shows the codes as letters of the Greek and math sets; wordexact reads `Fridrich trba` |

One more file, `812d181f1bef` (WP 3 for the Mac), stops WP with a dialog, so there is nothing to
compare it with.

### Left to later work, counted

| Group | Count |
|---|---|
| Graphics `DF 00/01/02` (Box), `DF 03` (Graph Line) | native 148, shipped 63 boxes not shown; lines 137 / 34 files; 366 graphics codes in the legacy conversions |
| Merge `DE` | native 16, shipped 1,783: `56/57` GETSTRING, `8E/8F` VARIABLE, `19` REWRITE, `05` DATE, `0D` ENDRECORD |
| Table styles | no separate function; table definition `D4 2A` packets of type 42h |
