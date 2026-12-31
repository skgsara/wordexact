# The file name code (`0xD4 0x2E` / `0x2F`)

Insert > Other > Filename and Path and Filename of WP 8.1 write a code that shows the name of the
document's file and follows it when the file is saved under another name. Found on 2026-12-31 by
making the codes in the live program and reading the saved bytes.

## How it was made

In live WP 8.1 (`xwp` in Docker against `Xvfb`): a new document was saved as `/out/fn0.wpd`, then
Insert > Other > Filename and Insert > Other > Path and Filename were chosen on two lines, and the
document was saved again. A second file was made from `tests/fixtures/phase5_multipage.wpd`, which has
more prefix packets.

## Bytes

Name only, in `/out/fn0.wpd`:

```
D4 2E 1E 00 83 01 0A 00 01 00 00 0E 00 66 00 6E 00 30 00 2E 00 77 00 70 00 64 00 1E 00 D4
66 6E 30 2E 77 70 64                                   "fn0.wpd" as ordinary text
D4 2F 0A 00 03 00 00 0A 00 D4
```

With the path:

```
D4 2E 28 00 83 01 0A 00 01 00 01 18 00 2F 00 6F 00 75 00 74 00 2F 00 66 00 6E 00 30 00 2E 00
77 00 70 00 64 00 28 00 D4
2F 6F 75 74 2F 66 6E 30 2E 77 70 64                    "/out/fn0.wpd"
D4 2F 0A 00 03 00 00 0A 00 D4
```

| Bytes | Meaning |
|---|---|
| `D4 2E`, size, ..., size, `D4` | the usual frame of a variable-length code |
| `83` | flags: prefix packet ids follow |
| `01`, `0A 00` | one packet id (10 in this file, 13 in the second file) |
| `01 00` | one byte of data that cannot be deleted |
| `00` or `01` | `00` the name alone, `01` the name with its path |
| `0E 00` + UTF-16LE | length in bytes, then the name as it stood when the file was written |
| `D4 2F ... 03 00 00 ...` | end code, no data |

The packet the code refers to has type `0x65`, flags `0`, and these ten bytes in both files:
`01 00 0A 00 00 00 01 00 00 00`. Both codes of the first file refer to the same packet (its use count is 2).
What the ten bytes mean is not known; wordexact writes them as they are.

## Behaviour

- `fn0.wpd` was copied to `renamed.wpd` and opened in WP: the text read `renamed.wpd` and
  `/work/renamed.wpd` at once, and so did the file after a save. WP writes the current name into
  the stored name and into the text whenever it opens or saves.
- The name changes after the file is written, not before (review, 2026-12-31): in a document
  without a name both codes show nothing and hold an empty name (`... 01 00 00 00 00` + size, then
  the end code at once). Saved as `/out/c.wpd`, the window showed `c.wpd | /out/c.wpd`, but the file
  still held the two empty codes. Saved again as `/out/c2.wpd`, the file `c2.wpd` held `c.wpd`
  and `/out/c.wpd`. So a file made by Save As carries the name from before that save.
- Reveal Codes of WP shows one `[Filename]` chip for the whole pair. wordexact shows the chip and
  then the name.

## In wordexact

`crates/wp-core/src/filename.rs` builds and reads the code; `Document::insert_filename` adds the
pair and the packet (one packet for all codes of a document), and `Document::refresh_filenames`
writes the current name into every pair of the text, headers, footers and notes. The window calls
it when a document is opened and after it is saved, as WP does. A document that was never saved
shows nothing, and gets its name in the window with the first save. The change of name is an entry
of the undo history: it moves the text behind the code, and entries made before it would otherwise
be undone at the wrong place (test `undo_after_a_save_that_changed_a_filename_removes_what_was_typed`).

Checked in both directions: the test `the_code_is_written_byte_for_byte_as_wp_writes_it` compares
with the bytes above; a file written by wp-gui (`scripts/test_phase14_gui_xvfb.py`, check
`commands`) was opened in live WP under another name: Reveal Codes showed two `[Filename]` chips
and the page showed the new name and path.

