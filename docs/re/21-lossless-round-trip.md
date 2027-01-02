# 21. Lossless round trip and the file skeleton of new documents

Opening and saving a WordPerfect 6-8 file must not change a byte, and an edit must not change
anything outside the edit. New documents should look as if WP 8.1 had written them.

## Result

| Check | Before | After |
| --- | --- | --- |
| 148 audit files (49 corpus, 99 shipped with WP 8.1), open and save | 3 identical | 148 identical |
| Same files, one character inserted in the middle and deleted | not tested | 148 identical |
| Same files, one word inserted in the middle | not tested | 148: only the word and the file size (header bytes 20-23) differ |
| All 1156 WP 6-8 documents in the corpus and the WP 8.1 installation, same three checks | not tested | 1154 pass; `styles` and `styles.us` (513 bytes, no index) cannot be opened |

There is no "unmodified, so return the original bytes" path: every save encodes the token list and
the packets. The two edit checks would fail with such a path.

Run it with `python3 scripts/test_lossless_roundtrip.py` (`--all` for the 1156 files). It prints
`SKIP` and succeeds when `reference/` is not set up. Synthetic versions of the cases are in
`crates/wp-core/tests/lossless_round_trip.rs`.

## Design

**A typed token stands for exactly one byte sequence.** `Token::Tab`, `Token::MarginLeft` and the
like have no room for the position or the replaced value that WP stores beside them. The decoder
therefore makes a typed token only if encoding it gives the same bytes again. Any other function
stays `Token::RawVariable`, with flags, prefix IDs and trailing data.

**Readers ask for the meaning.** `Token::typed()` returns the typed form of a raw tab, margin or
hard page (a borrowed or small owned value) and `Token::is_tab()` is a shortcut. Layout, Reveal
Codes, export, macros, merge and proofing use them, so a raw tab behaves like a tab. The result is
never stored back.

**Packets keep everything.** Order, flags, use counts and content are stored as read.
An edit that adds codes raises the use counts of their packets. Six corpus files of WP count one to
five uses fewer than there are codes, mostly of fonts; such a count stays until an edit adds a use.

`FileLeftovers` holds two rare details: unusual offsets of empty index slots, and bytes after the
recorded file size (three of the 148 files end with an extra `0x0A`). Both lists are normally empty.

**Edits patch.** Changing a style replaces only its codes and their lengths, changing the summary
replaces only the records that changed, and table commands keep the codes of rows, columns and cells
that they do not touch.

Memory: nothing is stored twice. `Token` has the same size; a tab or margin from a WP file now has a
heap body of 5 to 7 bytes. Peak memory for the largest corpus file is 25,212 KiB (24,920 before).

## New documents

Checked by typing the same keys into live WP 8.1 (Undo/Redo items and Proofread turned off, see
below) and into `wp-cli json`.

| Keystrokes | Document area |
| --- | --- |
| empty; `Hello`; bold; left margin 1.5"; tabs at the start of a line; hard page on line 1 and 2 | identical |
| font change; three font changes; size change | identical except one 16-bit checksum per font code |

### Codes completed on saving

While editing, new codes have a short form. `Document::to_wpd_bytes_with_layout()` completes them
(`crates/wp-core/src/wpd/complete.rs`); `to_wpd_bytes()` has no layout and writes the short form.
The GUI and the `wp-cli` commands `json`, `play-macro` and `generate` use the layout.

| Code | Form written by WP 8.1 |
| --- | --- |
| Left tab | `E0 11 0C00 00 0000 <end position> 0C00 E0`, position in WPU from the left paper edge |
| Margin | `D2 00 0E00 00 0200 <value> <replaced value> 0E00 D2` |
| Hard page | `D0 09 1500 00 0B00 0900 01 <y> <y below top margin> <line number> 01 20 1500 D0` |
| Font | `D4 1A/1B 1F00 80 01 <pid> 0800 <size> <checksum> <number> <size>` then number, size, pid, size and checksum of the replaced font. Numbers count distinct fonts in order of use; the initial font is 0 |

Codes that came from a file are never completed. If a file contains short codes (written by an
earlier wordexact), new codes in it stay short as well, because the two cannot be told apart.

### Prefix

New documents have the packets of WP in WP's order: `55 25 30 23`, packets made while editing, then
`77 34 02 10 6D`. The last five are added on saving (`WpdPrefix::new_document`), so that a font added
while editing gets the same prefix ID (5) as in WP, and undo can rely on packets being appended.
Page count (`10`) and font use counts are filled in. The earlier `5E` packet is gone: WP does not
write it.

Fonts with "Courier" in their name now get the packet that WP writes. With the earlier one, live
WP 8.1 showed BrushScript-WP instead of Courier.

### What cannot be identical

Two WP runs with the same keys differ in header bytes 28-511 and in bytes 8-19 of packet `34`
(memory remains). wordexact writes zeros.

Other known differences:

- Packet `55` of the initial font depends on the fonts and printer of the machine. This setup gives
  ITC Galliard; wordexact keeps Times New Roman. The Courier packet equals WP's; packets of
  other fonts have the right name and family but not all of WP's metrics.
- The checksum in font codes. It is not a function of packet and size alone: real files have several values
  for the same pair. wordexact writes a fixed value; WP ignored it when tested.

### Not done

- With default options WP also writes undo history (`F1`) and spelling state (`D4 5F`). wordexact does
  not. The comparison above therefore turned both off in WP.
- WP ends a line that holds an indent or two alignment codes with `D0 04` instead of `CC`; wordexact
  writes `CC`. Indents that wordexact inserts keep the short form without position. (The Tab key
  behind text writes an indent since 2027-01-01, see [note 18](18-native-outline-encoding.md).)
- Soft returns (`D0 01`) are not written into new documents.
- Tabs at centre, right, decimal or dot-leader stops, and codes inside headers, footers and
  notes, keep the short form.
- The page count of a loaded document is not updated after an edit.
- The line position of a hard page below a header has not been compared with WP.
- 25 shipped macros and icon files with index pointer 0 still cannot be opened, as before.

## Adding a typed code

1. Look at real bytes first (`wp-cli inspect`, or a file saved by live WP). Never invent a form.
2. Prefer an accessor on `RawVariableFunction` (like `font_size_50pt()`) to a new `Token` variant.
   The token stays raw, so nothing can be lost.
3. If a `Token` variant is needed, add its meaning to `RawVariableFunction::typed_equivalent()`. The
   decoder then uses the variant only where the bytes match, and `typed()` gives the meaning elsewhere.
4. Match on `&*token.typed()` when reading. Clone the original token, not the typed one, when copying.
5. To change a value, patch the bytes in place (`patch_non_deletable`), or replace only the record that
   changed. Do not rebuild a function or packet from parsed fields.
6. If WP stores a position or a replaced value, add the code to `is_short_code()` and
   `complete_codes()`, and compare with a live WP file.
7. Append packets; do not insert or reorder them. Prefix IDs are positions.
8. Add a byte test to `lossless_round_trip.rs` and run `scripts/test_lossless_roundtrip.py`.

## Blocks that hold part of a style or table

Seen in live WP 8.1 (Reveal Codes and the re-saved bytes) and implemented in
`crates/wp-core/src/document/block_edit.rs`:

| Keys | WP 8.1 |
|---|---|
| delete from before a heading into it | the text goes; the style's start codes stay where the block began |
| delete from inside a heading into the next paragraph | the paragraphs join, and the end codes `DD 08`..`DD 09` move behind the joined text |
| copy from inside a heading, paste | attributes only (`F2 01`, `F2 0C`), no `DD` codes |
| delete from before a table into a cell, or from a cell to behind the table | only text goes; every table code stays |
| copy the same blocks, paste | plain text: Cell becomes a left tab, Row a hard return, the table's start a hard return if text precedes it, Tbl Off nothing |
| Backspace at the start of a cell or behind a table | the cursor steps over the code, nothing is deleted (Tbl Def and the first Row are one step) |
| Delete at the end of a cell | nothing |

When a paragraph's Hard Return was wrapped by joining, WP stores it between `DD 08` and `DD 09`.

A whole table pasted into a cell also becomes text; see `25-native-tables.md`.

Not implemented: a block inside one table opens a Selection/Row/Column dialog when copied (its default
pastes the cells as a table) and a Columns/Rows/Cell Contents dialog when deleted; here it is copied as
text and only its text is deleted. Delete in front of Tbl Def opens a Delete Table dialog; here it does
nothing. Joining from the middle of one heading to the middle of another keeps the first heading's style;
that case was only checked to open, edit and save cleanly in WP.
