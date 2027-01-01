# File menu
<!-- index: File menu -->

## New, open and close
<!-- index: New; Open; Close; Open Password-Protected Document; password, open a document with -->

- **New** starts an empty document (Ctrl+N or Shift+F4).
- **Open...** shows the files of a directory (F4). Type a name, a path or the start of a name, or double-click. A protected document asks for its password.
- **Close** closes the document in front (Ctrl+F4). If it has changes you are asked first.

## Save
<!-- index: Save; Save As; Save Format; Save Password-Protected; password, save with; Save All -->

- **Save** writes the document to its file (Ctrl+S or F10). A document that came from another format asks which format to write. A document marked (Read Only) is open in another window, and Save asks for another name.
- **Save As...** writes it under another name or in another format (F3).
- **Save Password-Protected...** asks for a password. Nobody can open the file without it, you included.
- **Save All** saves every open document that was changed (Shift+Ctrl+S).

See [Files and formats](files.md) for what happens when a disk is full.

## Properties
<!-- index: Document Summary; Document Info; word count; author -->

- **Properties > Document Summary...** holds a descriptive name, author, subject, keywords and an abstract. They are saved in the file.
- **Properties > Document Info...** counts pages, words, lines and characters.

## Master documents
<!-- index: Master Document; subdocument; expand a master document; condense a master document -->

A master document holds links to other documents, its subdocuments, such as the chapters of a book.

- **Document > Subdocument...** puts a link to a document at the cursor.
- **Document > Expand Master...** brings in the text of the subdocuments.
- **Document > Condense Master...** takes it out again, and can save it to the files it came from.

All three open the same dialog.

## Settings of the whole document
<!-- index: Default Font; Current Document Style; Redline Method; font of the document -->

- **Document > Default Font...** sets the font the document starts with. Headers, footers and notes use it too.
- **Document > Current Document Style...** sets the margins, justification and line spacing the document starts with.
- **Document > Redline Method...** chooses how redlined text is marked on paper: in the printer's own way, or with a character beside the line.

## Compare documents
<!-- index: Add Compare Markings; compare documents; redline; strikeout; revisions -->

- **Document > Add Compare Markings...** compares the document with an older file. New text is marked with redline, removed text with strikeout.
- **Document > Remove Compare Markings** accepts the changes: it removes the redline marks and the struck-out text.
- **Document > Remove Strikeout Only** removes the struck-out text and keeps the redline marks.
- **Document > Reject Compare Changes** goes back to the older text.

## Page setup
<!-- index: Page Size; paper size; landscape; Subdivide Page; Margins -->

- **Page Setup > Page Size...** sets the paper and its direction from this page on.
- **Page Setup > Subdivide Page...** divides every sheet into smaller pages, for a folded leaflet for example.
- **Page Setup > Margins...** sets the four margins (Ctrl+F8). They hold from the cursor on.
- **Page Setup > Two-Sided Printing...** moves the text away from the edge where the pages are bound, and asks the printer for both sides of the paper.

## Print and export
<!-- index: Print; Output Options; Select Printer; PDF; PostScript; copies; two-sided printing -->

- **Print...** prints all pages, this page, or the pages you type, such as 1,3-5 (F5). **Output Options...** in that dialog has reverse order, both sides, and printing into a file.
- **Export PDF...** writes a PDF file that looks like the printed pages.
- Text in a font of the printer (Times, Helvetica, Courier) has other widths on paper than in the window, as in WordPerfect. Its lines and pages can then end at other places.
- **Export PostScript...** writes the same as PostScript.

## Preferences
<!-- index: Preferences; Display Preferences; Environment Preferences; Files Preferences; Summary Preferences; Font Preferences; Convert Preferences; Application Bar Preferences; Keyboard Preferences; Colors Preferences; Print Preferences; units of measure; timed backup, set the interval; keyboard, choose -->

**Preferences...** opens ten groups of settings that hold for all documents: Display, Environment, Files, Summary, Font, Convert, Application Bar, Keyboard, Colors and Print. They are kept in the file `.wprc/wordexact.ini` in your home directory.

- **Files** has the directories, and the time between two timed backups.
- **Keyboard** chooses between the keys of WordPerfect 8.1 for Linux, which this help describes, and those of WordPerfect 8 for Windows or WordPerfect 6.0 for DOS.

## Exit
<!-- index: Exit; quit the program -->

**Exit** ends the program (Shift+Ctrl+F4). You are asked about every document that was changed and not saved.
