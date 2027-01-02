# 26 — Native Links, Marks, Generated Lists, Cross-References and Subdocuments

Early wordexact versions stored these as private codes `0xDB 0x40..=0x72`, which WP 8.1 does not
know: nothing showed in WP, and its Generate had nothing to work on. wordexact now reads and writes
WP's own codes. They were learned by letting live `xwp` create each variant (macros and dialogs),
saving, and comparing the bytes, and were checked against the 1256 real and shipped WP files.

Bodies below are the bytes after the size word: `flags`, then (if `flags & 0x80`) the PID list, then
the size and bytes of the non-deletable area (`nd`), then the rest. Integers are little-endian. Names
are WP characters (`character | set << 8`) with a zero word at the end. The code is in
`crates/wp-core/src/refs.rs`.

## 1. Codes

| Feature | Code | Contents | Reveal Codes |
|---|---|---|---|
| Contents mark | `D4 0A` .. `D4 0B` | flags `01`; nd `level-1, 0, 0` | `Mrk Txt ToC` |
| List mark | `D4 0C` .. `D4 0D` | flags `01`; nd list name; then the PID of a `0B` packet | `Mrk Txt List` |
| Index mark | `D4 06` | packet `0E`: `00 00`, heading, subheading | `Index` |
| Authority | `D4 07` | packet `0D`, see below | `ToA` |
| Target | `D4 08` | packet `0F`: name | `Target` |
| Definition | `D3 16` | packet `0B`; nd = kind (0 contents, 1 list, 2 index, 3 authorities); 2 bytes | `Def Mark` |
| Generated text | `D3 08` .. `D3 09` | flags `01`; nd `00 00` | `Gen Txt` |
| Cross-reference | `D5 even` .. `D5 odd` | on: flags `83`, PIDs of counter (or 0) and target, then `size, name`; off: flags `03` | `Ref Pg` ... |
| Link | `D4 34` style on-part `D4 35` text `D4 36` off-part `D4 37` | packet `07` address, `17` bookmark, style `97` | `Hypertext` |
| Subdocument link | `D4 09` | packet `0C`: path; nd `00 00`; `C0 01 E0 00` | `Subdoc` |
| Subdocument text | `D4 0E` .. `D4 0F` | PIDs of path, 0, 0 / of path; takes the place of `D4 09` | `Subdoc Begin`, `Subdoc End` |

Every end code finishes with a `u32`: the offset of its begin code in the document area. WP fills it
in but does not need it: Generate works with zeros and with wrong values. wordexact fills it in for new
documents and leaves the codes of loaded files as they are.

`D5` subgroups: `00` counter, `02` box, `04` page, `06` secondary page, `08` chapter, `0A` volume,
`0C` paragraph, `0E` footnote, `10` endnote.

Packet `0D` has two forms. Full form (flags `05`): `01 00`, PID of an `08` packet (flags `06`) with
the text, **short form, then section name**. Short form (flags `00`): only the name.

Packet `0B`:

| Kind | Data |
|---|---|
| Contents | `levels+1:u16, style PID per level, page format PID, 0, mode per level, wrap last level, 0, 0` |
| List | `03 00, style, page format PID, counter PID, 01, mode, 0, name` |
| Index | `04 00, style 1, style 2, concordance PID, page format PID, 02, mode, flags (2 = combine pages), 0, 0` |
| Authorities | `02 00, style, page format PID, 0, 03, mode, flags (1 = keep underlining, 2 = combine), section` |

The PIDs are 0 where nothing was chosen. A page format is a packet `62`, the counter of captions a
packet `11`, a concordance a packet `07` with its path ([note 40](40-tools-menu.md)).

Modes: 0 no page number, 1 follows, 2 in parentheses, 3 flush right, 4 flush right with dots.

The packet needs flags `05`. Flags `09` also occur in WP files, but there WP says "No def codes found"
unless one of the use counts is higher.

Highlighted text is `FB r g b strength FB` .. `FC r g b strength FC`. One pair spans paragraphs. New
highlighting is yellow (`FF FF 00`) at 100%. Remove without a selection takes away the whole highlight
at the cursor. WP records `HighlightToggle ()`, `HighlightColor (Red: ; Green: ; Blue: ; Shade: )` and
`HighlightRemove ()`. Redline and strikeout are the
attributes `0A` and `0D`, as before. Bookmarks (`D4 25`) and comments (`D4 1D`) were native already.

## 2. What Generate writes

Both programs write the same text for the same file:

- One paragraph per entry with system style `98`..`9C` (contents), `9D`/`9E` (index), `9F` (list) or `A0`
  (authorities). Reveal Codes shows them as `TableOfCont1`, `Index1`, `List`, `TableOfAuth`. A
  contents entry of level 1 and each authority have an empty line before or after them, from the style.
- Contents and list entries keep the attributes and tabs inside the mark, without notes. Lists are in
  document order.
- Three or more pages in a row become `4-6` if pages are combined; two stay `4, 5`. There is no "passim".
- Index order: space, then `. , : ; ! ? " ' \` ( ) { } $ ¢ £ ¥ + - * / ^ < = > % # & @ \ _ | ~`, digits,
  Greek, letters, `[ ]`, other symbols by WP number. Accents and `å ø ß` count as the plain letter; `æ`,
  `ð`, `ñ` and `þ` are letters of their own after `a`, `d`, `n` and `z`. Headings that differ only
  in case or accents become one entry.
- Authorities are compared letter by letter in the same order, but a small letter comes before
  the same capital: `emilf`, `Émile`, `Emile a`. A short form without full form gives `*Short`
  in every section.
- A paragraph reference has the numbers of all levels without punctuation: `1.b.i`.
- Text between `F1 00` and `F1 01` is deleted (kept for WP's Undo). Its marks do not count.
- No empty line is added after the generated text. An earlier version of this note said that one is;
  files made for note 40 show that it was there before. Each run replaces only the generated text.

Differences that remain: when several headings are merged, WP mostly shows the first, but once took
`résumé` from `resume, résumé, Resume`; its sort is not stable. A hard return inside a mark is a space
in wordexact and a `D0 14` code in WP. In an index heading WP turns `-` into its hyphen code `84`.
Page numbers can differ where the page breaks do.

### Editing

In live WP 8.1 the codes around a mark, link, generated text or subdocument text belong together:

- Deleting a block that holds one of them, even nothing else, keeps both. Backspace or Delete at one of them
  removes both and leaves the text.
- A copy that holds only the start of a mark or of generated text gets the end too; one with only the
  end has neither. A copy of part of a link is plain text.
- WP stops responding (100 % CPU) after pasting a copy with only the start of a subdocument. wordexact
  copies plain text.
- A file with only one of the subdocument codes opens and saves in WP; it keeps a `Subdoc Begin` without its
  end and drops a `Subdoc End` without its begin.

`crates/wp-core/src/document/block_edit.rs` follows these rules. How condensing avoids losing text is in
[20](20-safe-saving.md).

## 3. Older wordexact files

`crates/wp-core/src/wpd/legacy_refs.rs` converts `0xDB 0x40..=0x72` when a file is loaded, in the text and in
headers, notes and other subdocuments. The numbered sections of authorities become "Section 1" and so on.
Two options have no place in WP and are dropped: "passim" and the button look of links (WP's buttons are
graphics boxes, `DF 00`). `tests/fixtures/legacy_reference_codes.wpd` is such a file.

## 4. Fonts

A font packet (`55`) starts with the average width, ascent, height of small letters, descent (of
10000) and slant, then family and weight. For the fonts in its list WP ends the name with 8 zero bytes.
wordexact writes WP's exact packets for Roman-WP, Helve-WP, Courier-WP and Times New Roman, and the
numbers of the first three for other fonts, by kind. Live WP goes by the name first: all 16 tested fonts from its
list came out right, and Arial, Helvetica, Swiss 721, Courier, Courier New and unknown names now
get a font of the right kind ("Courier" used to be italic because byte 16 was wrong). Typed curly quotes
are stored as `F0 20 04 F0` and `F0 1F 04 F0`, as in WP.

## 5. Checks against live WP 8.1

- A file with every feature: all codes have WP's names in Reveal Codes, none is unknown, links are blue
  and underlined, 0 % CPU when idle.
- Generate in WP and in wordexact gives the same text for a file with all four kinds of list, 27 index
  headings and all kinds of numbers; for `phase9_m2_longdoc.wpd`; and for the converted old file.
- Two files with every ASCII punctuation mark, accented headings and 27 authorities: same order.
- Six real files: the same entries, except for one hard return inside a mark; page numbers are equal in
  three, two have other page breaks.
- WP expands our link, and opens, edits and saves text that wordexact expanded.

## 6. Not done

- Numbers of boxes without a counter of that name are not worked out: a reference keeps the number WP
  wrote.
- The checksum word in font codes: it is not a function of the packet and the size (see
  [21](21-lossless-round-trip.md)). Metrics of other fonts are not WP's own.
- `E2`, `D1 16/17` are kept but not understood. `D4 5F` stands around words that WP's
  as-you-type checks looked at; it is kept, and hidden in Reveal Codes as in WP.
- Condensing in live WP a master that wordexact expanded was not tested.
