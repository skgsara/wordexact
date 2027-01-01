# Editing headers, footers, watermarks, notes and comments from the window

Seen in live WP 8.1 for Linux on 2027-01-01 (`xwp` in Docker against `Xvfb`): each command was
chosen from the Insert menu, text was typed, and the window titles and a capture were read.

## What WP does

| Part | Command | Dialog before | Where the text is typed | Window title |
|---|---|---|---|---|
| Header, footer | Insert > Header/Footer... | Headers/Footers: a Select group with the radio buttons Header A, Header B, Footer A, Footer B; beside it Create, Edit, Discontinue; below Cancel and Help | on the page, in place; the body text stays visible | `Document1 - Header A` |
| Footnote, endnote | Insert > Footnote > Create | none | on the page, at its foot, in place | `Document1 - Footnote` |
| | Insert > Footnote > Edit... | Edit Footnote: "Footnote Number:" with OK, Cancel, Help | the same | |
| | Insert > Footnote > New Number... | Footnote Number: Existing Number (Increase, Decrease), New Number, OK, Cancel, Help | | |
| | Insert > Footnote > Options... | Footnote Options: Numbering Method (Method, Characters, Restart Numbering on Each Page), Edit Numbering Style (In Text..., In Note...), Spacing Between Notes, Position (Below Text, Bottom of Page), Continued Footnotes (Amount to Keep Together, Insert (continued...) Message), Separator... | | |
| Watermark | Insert > Watermark... | Watermark: Select (Watermark A, Watermark B), Create, Edit, Discontinue, Cancel, Help | in a window of its own that shows a page; the text is drawn shaded | `Document1 - Watermark A` |
| Comment | Insert > Comment > Create | none | in a window of its own with its own menus and bars | `Document1 - Comment` |
| Text box | Insert > Text Box (Alt+F11) | none | in the box on the page; a click outside ends it | `Document1 - Text Box Editor` |

While a part is edited the property bar changes: previous and next part, and for a header page
numbering, a line, the pages it appears on, its distance from the text; for a comment Initials,
Name, Date and Time; for a watermark an image, a file, the pages and the shading. The last button
closes the part. The separate windows are closed by the same button.

## What wordexact does

Every part is edited in a window of its own (a document tab), named as WP names it
(`parts.wpd - Header A`). This is WP's way for comments and watermarks; for headers, footers and
notes WP edits on the page, which wordexact cannot do yet (the layout has no caret inside a header
or note). The window shows the part as a document: all editing commands, fonts and codes work in
it, and the codes of the part are kept. File > Close (Ctrl+F4) puts the text back; Save in the
window saves the document it belongs to; before a document is saved, printed, left or closed, what
its windows hold is put into it. One Undo in the document takes a whole visit to a window back.

- Insert > Header/Footer... and Insert > Watermark...: WP's dialogs. Create makes an empty part
  and opens its window. Two fields are not WP's: Pages (WP: a button of the editing window) and,
  for a watermark, Shading. Help opens the page about the dialog ([note 35](35-help.md)).
- Insert > Footnote (Endnote) > Create makes an empty note and opens its window. Edit... asks for
  the number. New Number... sets the number; Increase and Decrease are grey, because the code WP
  writes for them has not been read. Options... is wordexact's older dialog (method, characters,
  restart on each page, separator, space between notes), not WP's.
- Insert > Comment > Create, Edit (the comment before the cursor, or a double click on its mark)
  and Convert to Text.
- Boxes keep the Edit Box dialog (Shift+F11), which holds the text of a text box in a field.

Code: `Document::part_document`, `set_part_document` and `part_code_of` in
`crates/wp-core/src/part_text.rs`; `AppState::open_part_view` and `store_part_views` in
`crates/wp-gui/src/state.rs`; the dialogs in `crates/wp-gui/src/part_dialogs.rs`.

## Checked

- `scripts/test_phase14_gui_xvfb.py`, check `parts`: a header, a footnote, a comment and a
  watermark are made through the menus, the header and the note are changed again, and the saved
  file holds the four texts.
- That file was opened in live WP 8.1: the header, the note reference, the comment mark and the
  shaded watermark were on the page. WP saved it again, and wordexact read the four texts from
  WP's file unchanged.
- A document made in WP with a header, a watermark, a text box, a footnote and a comment was
  opened in wordexact; header, note and comment were changed in their windows and the document
  saved. WP opened it and showed the new header; after WP saved it, all five texts were read back.

Not checked: the note number in a note's window (it can be deleted there, as in WP); a part
changed in two documents at once; the placement and shading fields against WP's property bar.
