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

Also seen on 2027-01-01, with a file that has a header, a footnote and a text box with a caption: one
click on the text of the header begins to edit it at that letter (title `... - Header A`), and one
click in the text of the page ends that and puts the cursor there. One click on the text of a box
begins to edit it (title `... - Text Box Editor`), with the handles of the box shown. While a part is
edited New, Open, Save and Print are grey.

## What wordexact does

Headers, footers, notes, text boxes and captions are edited in their place on the page:

- A click on the text of one of them begins it, at the letter that was clicked. So do Create and Edit
  of the dialogs, and Insert > Text Box, which makes an empty box at the right margin that grows with
  its text (3.25 inches wide, as WP's).
- The text of the page stays in view and is laid out again with every change. All editing commands,
  fonts, codes, the selection, Show ¶ and Reveal Codes work in the part.
- A click elsewhere on the page, File > Close (Ctrl+F4) or a switch to another document ends it. One
  Undo in the document takes the whole visit back; Undo in the part goes step by step.
- Save works too (WP's is grey): it saves the document, and the part stays open. Print and the exports
  always put out the whole document.
- The title shows the part as WP's does. The part is no document tab and not in the Window menu.

An editing window of its own (a document tab, `parts.wpd - Comment`) is used for comments and
watermarks, as in WP, and for the rest in Draft view, which does not show headers and notes, and for
text that is turned sideways in its box. File > Close puts the text back.

How it works: every line of a part knows its packet and the tokens of its letters
(`crates/wp-core/src/layout/on_page.rs`). `DocumentLayout::with_part` makes a layout in which those
lines are the text, so the cursor, the mouse and the selection work in them without code of their own.
The part is a document in a session behind the others (`crates/wp-gui/src/state/on_page.rs`); its text
goes into the document it belongs to before each picture, and pages are laid out again from the one it
is edited on (`PagedLayout::part_changed`). Pages before that one show a changed header when editing ends.

Not done: the buttons of WP's property bar for a part (previous and next part, page numbering, the pages
it appears on, its distance from the text); the handles of the box while its text is edited.

- Insert > Header/Footer... and Insert > Watermark...: WP's dialogs. Create makes an empty part
  and puts the cursor in it. Two fields are not WP's: Pages (WP: a button of the editing window) and,
  for a watermark, Shading. Help opens the page about the dialog ([note 35](35-help.md)).
- Insert > Footnote (Endnote) > Create makes an empty note and puts the cursor in it. Edit... asks for
  the number. New Number... sets the number; Increase and Decrease are grey, because the code WP
  writes for them has not been read. Options... is wordexact's older dialog (method, characters,
  restart on each page, separator, space between notes), not WP's.
- Insert > Comment > Create, Edit (the comment before the cursor, or a double click on its mark)
  and Convert to Text.
- The Edit Box dialog (Shift+F11) still has the text of a text box in a field.

Code: `Document::part_document`, `set_part_document` and `part_code_of` in
`crates/wp-core/src/part_text.rs`; `AppState::open_part_view` and `store_part_views` in
`crates/wp-gui/src/state.rs`; the dialogs in `crates/wp-gui/src/part_dialogs.rs`.

## Checked

- `scripts/test_editing_xvfb.py`, check `onpage`: a header is changed after a click on it, saved while it
  is open, left with a click in the text; a footnote is made with the menu and closed; one Undo takes it back.
- `state/on_page.rs`: a header, a note, a box and a new footer; Undo and Redo of visits; the cursor behind a
  return at the end; that the whole document is there for a print.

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
