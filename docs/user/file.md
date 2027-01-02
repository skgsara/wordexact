# File menu
<!-- index: File menu -->

## New, open and close
<!-- index: New; Open; Close; Open Password-Protected Document; password, open a document with; File Browser -->

- **New** starts an empty document (Ctrl+N or Shift+F4).
- **Open...** shows the files of a directory (F4). Type a name, a path or the start of a name, or double-click. A protected document asks for its password.
- **Close** closes the document in front (Ctrl+F4). If it has changes you are asked first.

## ExpressDocs
<!-- index: ExpressDocs; templates; Personal Info; ExpressDocs Directory; letter, from a template; memo; fax; resume; invoice -->

**ExpressDocs...** makes a document from a template. Choose one in the list and press **Select**. It asks for what it needs, such as the name of the recipient, and puts your own name and address in. **File Info** changes the description of a template in your own directory.

- **User Info** holds your name, title, company, address, phone and fax. You are asked for them the first time. Leave out what you do not want in your documents.
- **Folder...** names the directory of your own templates. It is `.wprc/templates` in your home directory if you choose none.

A template of your own is a WordPerfect document whose name ends in `.wpt`. Its descriptive name (File > Properties > Document Summary) stands in the list. It can ask with the merge command GETSTRING and show the answer with VARIABLE, see Tools > Merge. The variables wptName, wptTitl, wptComp, wptAddr, wptCity, wptPhon and wptFax hold your User Info. The text `*BEGIN*` marks where typing starts.

## Version control
<!-- index: Version Control; Version Control Save Current; Version Control Save; Version Control Retrieve; Version Control Preferences; versions of a document; older text, get back -->

Version Control keeps earlier states of a document in one file beside your settings, or beside the document.

- **Version Control > Save Current...** saves the document and keeps its state as a version, with a comment.
- **Version Control > Retrieve Current...** lists the versions. Choose one and press **Retrieve**. **Yes** puts it in place of the document; the state before that is kept as a permanent version, if it was none yet. **No** opens it as a new document.
- **Version Control > Retrieve Document...** does the same for a file that is not open.
- **Version Control > Preferences...** sets how many temporary versions are kept, and where.

Temporary versions make room: when there are more than the number you set, the oldest goes. Permanent versions always stay. WordPerfect 8.1 for Linux reads the same files.

## Files on other computers
<!-- index: Remote Open; Remote Save; Remote Display; Remote Window; scp -->

- **Remote Open...** fetches a file from another computer and opens it as a new document, or puts it into the text.
- **Remote Save...** writes a copy of the document there.
- **Remote Window...** opens a new window of wordexact on another X display, such as `host:0`.

The files are copied with `scp`, so you need an account there and a key that works without typing a password.

## Save
<!-- index: Save; Save As; Save Format; Save Password-Protected; password, save with; Save All -->

- **Save** writes the document to its file (Ctrl+S or F10). A document that came from another format asks which format to write. A document marked (Read Only) is open in another window, and Save asks for another name.
- **Save As...** writes it under another name or in another format (F3). Mark **Save with Password** to protect the file. Letters that WordPerfect's format has no place for, such as Chinese ones, are asked about first.
- **Save Password-Protected...** asks for a password. Nobody can open the file without it, you included.
- **Save All** saves every open document that was changed (Shift+Ctrl+S).

See [Files and formats](files.md) for what happens when a disk is full.

## Properties
<!-- index: Document Summary; Document Info; word count; author; Document Information -->

- **Properties > Document Summary...** holds a descriptive name, author, subject, keywords and an abstract. They are saved in the file.
- **Properties > Document Info...** counts pages, words, lines and characters.

## Master documents
<!-- index: Master Document; subdocument; expand a master document; condense a master document; Include Subdocument; Expand Master Document; Condense/Save Subdocuments -->

A master document holds links to other documents, its subdocuments, such as the chapters of a book.

- **Document > Subdocument...** puts a link to a document at the cursor.
- **Document > Expand Master...** brings in the text of the subdocuments you mark.
- **Document > Condense Master...** takes it out again, and saves it to the files it came from. You choose both for each subdocument.

## Settings of the whole document
<!-- index: Default Font; Current Document Style; Redline Method; font of the document -->

- **Document > Default Font...** sets the font the document starts with. Headers, footers and notes use it too.
- **Document > Current Document Style...** opens the codes the whole document starts with in a window of its own, the Styles Editor. Choose margins, a font or line spacing in the menus there, and press OK in the bar. Cancel leaves the style as it was. **Use as Default** on the bar makes it the start of every new document.
- **Document > Redline Method...** chooses how redlined text is marked on paper: in the printer's own way, or with a character beside the line.

## Compare documents
<!-- index: Add Compare Markings; compare documents; redline; strikeout; revisions; Remove Markings -->

- **Document > Add Compare Markings...** compares the document with an older file. New text is marked with redline, removed text with strikeout.
- **Document > Remove Compare Markings...** accepts the changes: it removes the redline marks and the struck-out text. The dialog can also take away only the struck-out text.
- **Document > Remove Strikeout Only** removes the struck-out text and keeps the redline marks.
- **Document > Reject Compare Changes** goes back to the older text.

## Page setup
<!-- index: Page Size; paper size; landscape; Subdivide Page; Margins -->

- **Page Setup > Page Size...** sets the paper and its direction from this page on.
- **Page Setup > Subdivide Page...** divides every sheet into smaller pages, for a folded leaflet for example.
- **Page Setup > Margins...** sets the four margins (Ctrl+F8). They hold from the cursor on.
- **Page Setup > Two-Sided Printing...** moves the text away from the edge where the pages are bound, and asks the printer for both sides of the paper.

## Print and export
<!-- index: Print; Output Options; Booklet Printing; Multiple Pages; Print Quality; Select Printer; PDF; PostScript; copies; two-sided printing; Printer Control -->

- **Print...** prints all pages, this page, the selected text, or some of the pages (F5). **Output Options...** in that dialog has reverse order, both sides, and printing into a file.
- **Multiple Pages** in the Print dialog asks for pages, secondary pages, chapters and volumes, such as `1,3-5` or `7-`. A page is printed if it fits every field that is filled in.
- **Booklet Printing** in Output Options puts the pages of a document that is subdivided into halves (**Page Setup > Subdivide Page...**) on the sheets in such an order that they can be folded and laid into each other.
- **Print Quality** and **Print Color** ask the printer for a draft or for black only.
- **Print Document** prints the whole document at once, without a dialog.
- **Printer Control...** shows your printers and the jobs that wait. **Cancel Job** takes one out.
- **Export PDF...** writes a PDF file that looks like the printed pages.
- Text in a font of the printer (Times, Helvetica, Courier) has other widths on paper than in the window, as in WordPerfect. Its lines and pages can then end at other places.
- **Export PostScript...** writes the same as PostScript.

## Web pages and mail
<!-- index: Internet Publisher; Publish to HTML; web page; Send Mail; mail; attachment -->

- **Internet Publisher...** starts a web page, takes out of a document what a page cannot show, publishes it, or starts your browser.
- **Send to > HTML...** writes the document as a web page. Its pictures go into a directory beside the page.
- **Send to > Mail...** asks whether to attach the document, and for address, subject and text. Then your mail program shows the message. Nothing is sent until you send it there.

## File Manager
<!-- index: File Manager; File Manager Setup; QuickFinder; QuickList; Viewer; Copy; Move/Rename; Delete; Change Mode; Other Directory; Create Directory; First Page; Entire Document; copy a file; delete a file; find a file -->

**File Manager...** is the dialog of Open with its menus. Mark a file in the list first.

- The menu **Files** copies, moves, renames, deletes and prints files, makes directories, and changes who may read a file.
- The menu **Display** shows the descriptive names of documents, files whose name begins with a dot, and the QuickList.
- The menu **Search** finds the files that hold a word, on their first page or anywhere. **QuickFinder...** looks through other directories too.
- **View...** shows the text of a file without opening it.
- The **QuickList** holds the directories you need often. Write them in Display > Change File Manager Setup.

## Preferences
<!-- index: Preferences; Display Preferences; Environment Preferences; Files Preferences; Summary Preferences; Font Preferences; Convert Preferences; Application Bar Preferences; Keyboard Preferences; Colors Preferences; Print Preferences; units of measure; timed backup, set the interval; keyboard, choose -->

**Preferences...** opens ten groups of settings that hold for all documents: Display, Environment, Files, Summary, Font, Convert, Application Bar, Keyboard, Colors and Print. They are kept in the file `.wprc/wordexact.ini` in your home directory.

- **Files** has the directories, and the time between two timed backups.
- **Keyboard** chooses between the keys of WordPerfect 8.1 for Linux, which this help describes, and those of WordPerfect 8 for Windows or WordPerfect 6.0 for DOS.

## Exit
<!-- index: Exit; quit the program -->

**Exit** ends the program (Shift+Ctrl+F4). You are asked about every document that was changed and not saved.
