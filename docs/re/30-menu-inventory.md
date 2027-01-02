# WP 8.1 menu inventory (Phase 14 checklist)

Every command in the menus of WordPerfect 8.1 for Linux, as seen in the running program, and what
wordexact has for it. This is the list Phase 14 works through.

## How it was observed

`xwp` ran in Docker against `Xvfb` at 1024x768 (see [reference/NOTES.md](../../reference/NOTES.md)).
Each menu title was clicked with `xdotool`, each cascade item clicked in turn, and the screen was
captured after each click. A document with some text was open, so that fewer items were greyed.
The names below are read from those captures; three dots mean the command opens a dialog.

WP 8.1 for Linux has two windows: a small control window (Program, Preferences, Window, Help) and
one window per document (File to Help). The Window and Help menus are the same in both.

The third column is a hand classification, from wordexact's menu table and the code behind it:

- **working**: the command exists and does what WP's does, even if its dialog is simpler.
- **shallow**: something exists, but less than WP's command (the note says what).
- **missing**: no equivalent.

It says nothing about how exactly a working command matches WP in layout or in the file; that is
the subject of the other notes.

## Menus of the document window


### File

| Command | Key shown in the menu | wordexact | Note |
|---|---|---|---|
| New |  | working | File > New |
| ExpressDocs... |  | working | eleven templates of our own and the user's directory, see [note 41](41-file-menu.md) |
| Open... | F4 | working | WP's file dialog rebuilt, see [note 34](34-wp-dialogs.md) |
| Close | Ctrl+F4 | working |  |
| Save | Ctrl+S | working |  |
| Save As... | F3 | working | WP's file dialog rebuilt, see note 34 |
| Remote Open... |  | working | with `scp` in place of `rcp`, see note 41 |
| Remote Save... |  | working | same |
| Properties > Document Summary... |  | working |  |
| Properties > Document Info... |  | working |  |
| Version Control > Save Current... |  | working | WP's own file format, see note 41 |
| Version Control > Retrieve Current... |  | working | see note 41 |
| Version Control > Retrieve Document... |  | working | see note 41 |
| Version Control > Preferences... |  | working | see note 41 |
| Document > Subdocument... |  | working | see [note 40](40-tools-menu.md) |
| Document > Expand Master... |  | working | see note 40 |
| Document > Condense Master... |  | working | see note 40 |
| Document > Default Font... |  | working | see [note 37](37-format-commands.md) |
| Document > Current Document Style... |  | working | the codes of the style in a window of their own, with Use as Default, [note 40](40-tools-menu.md) |
| Document > Redline Method... |  | working | see note 37 |
| Document > Add Compare Markings... |  | working |  |
| Document > Remove Compare Markings... |  | working | three menu items instead of one dialog |
| Page Setup > Page Size... |  | working |  |
| Page Setup > Subdivide Page... |  | working |  |
| Page Setup > Margins... | Ctrl+F8 | working |  |
| Page Setup > Two-Sided Printing... |  | working | see note 37 |
| Print... | F5 | working | WP's dialog rebuilt, see note 34 |
| Print Document |  | working | prints at once, as WP does |
| Internet Publisher... |  | working | without Browser Preferences, see note 41 |
| Send to > Novell GroupWise... |  | missing | grey in WP without GroupWise; left out |
| Send to > Mail... |  | working | shows the message in the user's mail program, see note 41 |
| Send to > HTML... |  | working | see note 41 |

### Edit

| Command | Key shown in the menu | wordexact | Note |
|---|---|---|---|
| Undo |  | working | Ctrl+Z works in WP though the menu shows no key |
| Redo |  | working |  |
| Undo/Redo History... |  | working | the entries are named by what they changed, not by WP's command names; no Options |
| Cut | Ctrl+X | working |  |
| Copy | Ctrl+C | working |  |
| Paste | Ctrl+V | working |  |
| Paste Special... |  | working | WP's two choices, see note 39 |
| Append |  | working |  |
| Repeat Next Action... |  | working | keys and commands of menus and buttons, see note 39 |
| Convert Case > lowercase |  | working |  |
| Convert Case > UPPERCASE |  | working |  |
| Convert Case > Initial Capitals |  | working |  |
| Select > Sentence |  | working | same range as WP (checked live) |
| Select > Paragraph |  | working | same range as WP (checked live) |
| Select > Page |  | working |  |
| Select > All |  | working | Ctrl+A in WP too (pressed live) |
| Select > Tabular Column |  | working | see [note 39](39-editing-selections.md) |
| Select > Rectangle |  | working | see note 39 |
| Select > Table |  | working | whole cells, see note 39 |
| Edit Graphic Box... | Shift+F11 | working | with WP's box commands on the box (note 38) |
| Edit Graphic Line... |  | working |  |
| Find and Replace... | Ctrl+F2 | working | F2 opens it too in WP |
| Go To... | Ctrl+G | working |  |

### View

| Command | Key shown in the menu | wordexact | Note |
|---|---|---|---|
| Draft | Ctrl+F5 | working |  |
| Page | Shift+Ctrl+F5 | working | Alt+F5 too |
| Web Page |  | working | the text in a view as wide as the window; with WP's own menus for it, without Line Break (note 39) |
| Toolbars... |  | working | WP's 17 bars; buttons without a command are left out, see note 39 |
| Ruler |  | working | Alt+Shift+F3 in WP (pressed live), not shown in the menu |
| Guidelines... |  | working | see note 39 |
| Shadow Cursor |  | working | see note 39 |
| Graphics |  | working | empty frames as in WP |
| Table Gridlines |  | working | grey sides of all cells in place of lines and fills |
| Hidden Text |  | working | see note 37; the Hidden box of the Font dialog makes it |
| Show ¶ |  | working | WP's marks, drawn by wp-render; see "Show ¶" below |
| Reveal Codes | Shift+Ctrl+F3 | working | Alt+F3 too |
| Zoom... |  | working |  |

### Insert

| Command | Key shown in the menu | wordexact | Note |
|---|---|---|---|
| Symbol... | Ctrl+W | working |  |
| Date/Time... |  | working | Ctrl+D inserts the date text in WP |
| Bullets & Numbering... |  | working |  |
| Table... | F12 | working |  |
| Header/Footer... |  | working | WP's dialog; the text is typed on the page ([note 33](33-editing-parts.md)) |
| Footnote > Create |  | working | typed on the page, see note 33 |
| Footnote > Edit... |  | working | WP's dialog, then on the page |
| Footnote > New Number... |  | working | Increase, Decrease and New Number, see note 37 |
| Footnote > Options... |  | working | with the separator dialog (note 37) and the number styles ([note 40](40-tools-menu.md)) |
| Endnote > Create |  | working | as Footnote |
| Endnote > Edit... |  | working | as Footnote |
| Endnote > New Number... |  | working | as Footnote |
| Endnote > Options... |  | working | as Footnote |
| Endnote > Placement... |  | working |  |
| Watermark... |  | working | WP's dialog and an editing window of its own, as in WP; an image as watermark is not offered |
| Graphics > From File... | F11 | working |  |
| Graphics > Draw Picture |  | working | curves, arcs, freehand, patterns, groups and turning as in WP Draw; no skewing, shadows or pattern fills (note 38) |
| Graphics > Chart... |  | working | opens and writes WP's charts with their looks: depth, lying, overlapping and 100 percent bars, legend, labels, grid, axis (note 38) |
| Graphics > Custom Box... |  | working |  |
| Shape > Draw Line |  | working |  |
| Shape > Horizontal Line | Ctrl+F11 | working |  |
| Shape > Vertical Line |  | working |  |
| Shape > Custom Line... |  | working |  |
| Shape > Polyline |  | working |  |
| Shape > Polygon |  | working |  |
| Shape > Rectangle |  | working |  |
| Shape > Rounded Rectangle |  | working |  |
| Shape > Circle |  | working |  |
| Shape > Ellipse |  | working |  |
| Shape > Arrow |  | working |  |
| Text Box |  | working | an empty box with the cursor in it, as in WP; Alt+F11 and Shift+Ctrl+F11 in WP |
| Comment > Create |  | working | a window of its own, as in WP |
| Comment > Edit |  | working | the comment before the cursor; also a double click on the comment mark |
| Comment > Convert to Text |  | working | the comment before the cursor |
| Equation... |  | working | formulas as WP sets them, its palettes; differences in note 38 |
| Spreadsheet/Database > Import... |  | working | CSV, WK1, XLS, XLSX; see note 41 |
| Spreadsheet/Database > Create Link... |  | working | see note 41 |
| Spreadsheet/Database > Edit Link... |  | working | see note 41 |
| Spreadsheet/Database > Update... |  | working | see note 41 |
| Spreadsheet/Database > Options... |  | working | see note 41 |
| Other > Filename |  | working | WP's code, see note 31 |
| Other > Path and Filename |  | working | WP's code, see note 31 |
| Other > Counter... |  | working |  |
| Other > Bar Code... |  | working |  |
| File... |  | working |  |
| New Page |  | working | Ctrl+Enter |

### Format

| Command | Key shown in the menu | wordexact | Note |
|---|---|---|---|
| Font... | F9 | working | WP's dialog rebuilt, see note 34 |
| Line > Tab Set... |  | working |  |
| Line > Height... |  | working | WP's code, see note 32 |
| Line > Spacing... |  | working |  |
| Line > Numbering... |  | working | see note 37 |
| Line > Center | Shift+F7 | working |  |
| Line > Flush Right | Shift+Ctrl+F7 | working | Alt+F7 too |
| Line > Flush Right with Dot Leaders |  | working |  |
| Line > Other Codes... |  | working | WP's dialog (Ctrl+F6); 14 of its 16 codes, see note 32 |
| Paragraph > Format... |  | working | WP's codes, see note 32 |
| Paragraph > Drop Cap |  | working | the settings of WP's drop cap property bar stand in one dialog, see note 37 |
| Paragraph > Border/Fill... |  | working | all 30 border and 31 fill styles, colours; no Customize Style, see notes 32 and 35 |
| Paragraph > Indent | F7 | working |  |
| Paragraph > Hanging Indent | Ctrl+F7 | working |  |
| Paragraph > Double Indent |  | working |  |
| Paragraph > Back Tab |  | working |  |
| Columns... |  | working |  |
| Page > Page Setup > Page Size... |  | working | same four commands as File > Page Setup |
| Page > Page Setup > Subdivide Page... |  | working |  |
| Page > Page Setup > Margins... | Ctrl+F8 | working |  |
| Page > Page Setup > Two-Sided Printing... |  | working | as File > Page Setup |
| Page > Center... |  | working |  |
| Page > Suppress... |  | working |  |
| Page > Delay Codes... |  | working |  |
| Page > Force Page... |  | working | WP's code, see note 32; None changes nothing, as in WP |
| Page > Page Numbering > Numbering... |  | working |  |
| Page > Page Numbering > Insert Page Number > Page Number | Ctrl+P | working |  |
| Page > Page Numbering > Insert Page Number > Secondary Number |  | working |  |
| Page > Page Numbering > Insert Page Number > Chapter Number |  | working |  |
| Page > Page Numbering > Insert Page Number > Volume Number |  | working |  |
| Page > Page Numbering > Insert Page Number > Total Pages |  | working |  |
| Page > Page Numbering > Count Pages... |  | working | wordexact counts pages by itself; the dialog says how many |
| Page > Border/Fill... |  | working | as for paragraphs, see note 37 |
| Justification > Left | Ctrl+L | working |  |
| Justification > Right | Ctrl+R | working |  |
| Justification > Center | Ctrl+E | working |  |
| Justification > Full | Ctrl+J | working |  |
| Justification > All |  | working |  |
| Margins... | Ctrl+F8 | working |  |
| Make It Fit... |  | working | WP's dialog and codes, see note 32; the factor is found in wordexact's own layout |
| Keep Text Together... |  | working |  |
| Typesetting > Advance... |  | working |  |
| Typesetting > Overstrike... |  | working | see notes 32 and 35 |
| Typesetting > Printer Command... |  | working | see note 37 |
| Typesetting > Word/Letter Spacing... |  | working | with Set Pitch, see note 37 |
| Typesetting > Manual Kerning... |  | working | see note 37 |
| Envelope... |  | working |  |
| Labels... |  | working |  |
| QuickFormat... |  | working | see note 37 |
| Graphics Styles... |  | working | box, line, border and fill styles |
| Styles... | Shift+Ctrl+F8 | working | Alt+F8 too; WP's list with Options, name, description, type, Enter key, off codes; no Setup and Reset, [note 40](40-tools-menu.md) |

### Tools

| Command | Key shown in the menu | wordexact | Note |
|---|---|---|---|
| Spell Check... | Ctrl+F1 | working |  |
| Thesaurus... | Shift+Ctrl+F1 | working | Alt+F1 too |
| Grammatik... |  | shallow | Alt+Shift+F1 too; a checker of our own with 34 rule classes, five of them about the structure of sentences; it knows common words only, [note 40](40-tools-menu.md) |
| QuickCorrect... |  | working | with the words of QuickLinks and the exceptions to capitals, [note 39](39-editing-selections.md) |
| Proofread > Off |  | working |  |
| Proofread > Spell-As-You-Go |  | working |  |
| Proofread > Grammar-As-You-Go |  | shallow | the same rules, without those of style |
| Proofread > Prompt-As-You-Go |  | working | corrections and words of a similar meaning on the property bar |
| Language > Settings... |  | working | spelling follows it where a hunspell list is installed, hyphenation only for English, [note 40](40-tools-menu.md) |
| Language > Hyphenation... |  | working |  |
| Language > Character Mapping... |  | working | US ASCII, Cyrillic and Greek with our own tables, [note 40](40-tools-menu.md) |
| Macro > Play... | Shift+Ctrl+F10 | working | Alt+F10 and Shift+F10 too; macros can show their dialogs, [note 40](40-tools-menu.md) |
| Macro > Record... | Ctrl+F10 | working | tables, notes, boxes and charts too, no shapes, [note 10](10-macros-and-preferences.md) |
| Macro > Pause |  | working |  |
| Macro > Edit... |  | working |  |
| Macro > Macro Toolbar |  | working | Play, Command Inserter, Save & Compile, Save As, Options |
| Address Book... |  | working | our own; WP for Linux only starts a program of somebody else, [note 40](40-tools-menu.md) |
| Merge... | Shift+F9 | working | WP's dialogs and bars, [note 40](40-tools-menu.md) |
| Sort... | Shift+Ctrl+F9 | working | Alt+F9 too |
| Define Outline... |  | working | Create, Edit with Associated Style, Copy, Delete, Reset, Setup with a personal library, Retrieve, Save As, [note 40](40-tools-menu.md) |
| Highlight > On |  | working |  |
| Highlight > Print/Show |  | working | see note 37 |
| Highlight > Remove |  | working |  |
| Highlight > Color... |  | working |  |
| Hyperlink... |  | working |  |
| Bookmark... |  | working | Ctrl+Q finds and Shift+Ctrl+Q sets the QuickMark in WP |
| Reference > List |  | working | bar and dialogs, [note 40](40-tools-menu.md) |
| Reference > Index |  | working | with concordance |
| Reference > Cross-Reference |  | working | with counters and captions |
| Reference > Table of Contents |  | working |  |
| Reference > Table of Authorities |  | working | full and short forms |
| Reference > Generate... | Ctrl+F9 | working | with Save Subdocuments and Build Hypertext Links, [note 40](40-tools-menu.md) |

### Window

| Command | Key shown in the menu | wordexact | Note |
|---|---|---|---|
| Cascade |  | working |  |
| Tile Top to Bottom |  | working | every frame shows its own document |
| Tile Side by Side |  | working | every frame shows its own document |
| Minimize All |  | working | titles at the bottom of the workspace; a click brings a document back |
| Close All |  | working |  |

### Help

| Command | Key shown in the menu | wordexact | Note |
|---|---|---|---|
| Contents... | F1 | working | our own pages in a help window, see [note 35](35-help.md) |
| Search for Help on... |  | working | see note 35 |
| PerfectExpert |  | shallow | WP's panel and pages; the buttons whose command is missing here are left out, see note 35 |
| Macros... |  | working | our pages about macros and the list of commands |
| Online Help |  | working | opens the project's page after asking; WP has a submenu with three of Corel's web pages and a manual |
| About Corel WordPerfect... |  | working | Help > About wordexact |

### Program (control window)

| Command | Key shown in the menu | wordexact | Note |
|---|---|---|---|
| New Window | Ctrl+N | working | Window > New Window; Ctrl+N makes a new document in the same window |
| Open Window... |  | working | Window > Open Window |
| Remote Window... |  | shallow | X11 only and not tried with a second machine, see note 41 |
| Save All | Shift+Ctrl+S | working | File > Save All |
| File Manager... |  | working | the Open dialog, see note 41 |
| Printer Control... |  | working | printers and jobs of the system (CUPS), see note 41 |
| Exit | Shift+Ctrl+F4 | working | File > Exit |
| Preferences (button) |  | working | File > Preferences |

## Totals

| Menu | Commands | Working | Shallow | Missing |
|---|---:|---:|---:|---:|
| File | 32 | 31 | 0 | 1 |
| Edit | 23 | 23 | 0 | 0 |
| View | 13 | 13 | 0 | 0 |
| Insert | 46 | 46 | 0 | 0 |
| Format | 51 | 50 | 1 | 0 |
| Tools | 32 | 30 | 2 | 0 |
| Window | 5 | 5 | 0 | 0 |
| Help | 6 | 5 | 1 | 0 |
| Program (control window) | 8 | 7 | 1 | 0 |
| **All** | 216 | 210 | 5 | 1 |

Format > Page > Page Setup repeats the four commands of File > Page Setup; they are counted in both
places, because both are in WP's menus.

## What wordexact's menus have and WP's do not

The menu bar follows the order and names above (`crates/wp-gui/src/menus.rs`). Commands WP lacks in
its menus stay where removing them would lose a function:

| Command | Why it stays |
|---|---|
| File > Save Password-Protected... | WP asks for the password from its Save As dialog (Save with Password), and so does wordexact's now |
| File > Export PDF..., Export PostScript... | WP 8.1 for Linux has no PDF export |
| File > Preferences..., Exit, Save All | in WP's control window (Preferences button, Program menu); wordexact has one window |
| File > Document > Remove Strikeout Only, Reject Compare Changes | choices of WP's Remove Compare Markings dialog |
| View > Two Pages | WP 8.1 for Linux has no such view |
| View > Show Comments | |
| Insert > Floating Cell... | a choice of WP's Create Table dialog |
| Format > Page > Page Numbering > Number Values... | part of WP's Numbering dialog |
| Format > Table > ... | on the table's QuickMenu and property bar in WP |
| Tools > Outline Promote, Outline Demote | on WP's outline property bar |
| Tools > Set QuickMark, Find QuickMark | in WP's Bookmark dialog, and on the same keys |
| Window > Maximize, Document Tabs, Next Document, Previous Document, Reset Layout | all documents share one frame |

Removed from the menus, because a key, a bar or a dialog does the same: Insert > Hard Return, Tab
and Hard Space (keys; Hard Space is also under Format > Line > Other Codes); the nine character
attributes of the Format menu (Font dialog, property bar, keys); View > Toolbar, Property Bar and
Application Bar (View > Toolbars...); Tools > Word Count and Document Information (File >
Properties > Document Info now shows words, characters and lines); Window > Close Document (File >
Close); Help > Keyboard Shortcuts (Help > Contents).

The check marks and the grey state of menu items were never updated before 2026-12-31: FLTK finds
an item only by its path with the `&` marks, and the window asked without them. The Window menu
listed a document twice after its name changed, for the same reason.

## Commands looked at in live WP

- **Select > Sentence** with the cursor in "Ccc" of `Aaa bbb.  Ccc ddd? Eee fff! Ggg.` selected
  `Ccc ddd? `: from the first letter over the end mark and the spaces after it. **Select >
  Paragraph** selected the paragraph with its `[HRt]`.
- **Undo/Redo History** is a window with two lists (Undo, Redo) and the buttons Undo, Redo,
  Options, Close and Help; its entries read Type, QuickCorrect, SelectDelete.
- **Repeat Next Action** asks "Number of Times to Repeat Next Action" (8 at first) with Use as
  Default, OK, Cancel, Help.
- **Set Zoom** offers 50%, 75%, 100%, 150%, 200%, Margin Width, Page Width, Full Page and Other.
- **Toolbars** lists Property Bar, Application Bar, WordPerfect 8, WordPerfect 7, WordPerfect 6,
  Font, Format, Graphics, Hyperlink Tools, Legal and more, each with a check box.
- **Guidelines** has check boxes Table, Margins, Columns, Headers/Footers and Use as Default.
- **Show ¶**: see the section below.
- **Select > Table** (cursor in a table of one row with "a1" and "b1") showed all three cells in
  reverse video, whole cells and not only their text. Typing `Z` then emptied every cell and put
  the `Z` into the cell of the cursor; the table stayed. wordexact selects a run of text between
  two places, so this needs a selection of cells and was not built. Tabular Column and Rectangle
  were grey in WP's menu without a selection.
- The Format menu's letter is r (Fo_r_mat).

## Show ¶

Captured in live WP at 50, 75, 100, 150 and 200 percent zoom (2027-01-01). The marks are fixed
bitmaps: they have the same size at every zoom, and stand at the place of their code.

| Code | Mark | Size (w x h) | Where |
|---|---|---|---|
| space, hard space | a filled square | 3 x 3 | in the middle of the space's width; rows 4 to 2 above the lowest row of the letters |
| hard return | a pilcrow with two stems | 6 x 8 | 2 columns behind the end of the line's text; its stems stand on the lowest row of the letters |
| tab (left, centre, right, decimal, each with and without dot leaders) | an arrow to the right | 9 x 7 | from the column where the tab starts; rows 8 to 2 above the lowest row of the letters |
| indent (`[Hd Left Ind]`) | two angles pointing at each other with a line through them | 9 x 7 | as a tab |
| centre on margins | a diamond of two nested outlines | 10 x 7 | as a tab; the code stands at the left margin, not at the centred text |
| flush right | an arrow to a bar | 9 x 7 | as a tab, where the code stands |

Nothing is drawn for a hard page or a soft return. The left margin guideline is drawn
over a mark that starts at the margin (its left column is hidden there). With dot leaders, WP also
puts a square into each gap between the dots. A soft hyphen shows as a filled square over the
place where it stands.

wordexact: `crates/wp-render/src/show_symbols.rs` holds the bitmaps and the placing;
`RenderConfig::show_symbols` switches them on (View > Show ¶, `wp-cli render --show-symbols`).
Compared with captures of WP on the same two documents, rendered with the same font at 100%: on
the lines whose text wordexact draws in the same pixel rows as WP, the marks for a space, a hard
space, a tab, an indent and a hard return are in the same pixels. On the lines where wordexact's
text is one row lower than WP's (a known fault of the canvas, not of the marks) the marks are one
row lower with the text. Where wordexact's letters are a column off, a mark behind them is too.

Spaces in headers, footers and notes are marked too, and in cells the marks move with the letters (2027-01-02, two fixtures). An advance
is a plus with an arrow, 10 x 5; before an advance down it stands at the old height. An indent followed by a back tab shows
nothing. WP shows a tab arrow for a back tab at the margin the line was moved out from; wordexact shows none. In those
captures words marked by the spelling checker stand up to a pixel elsewhere, as note 29 (6.3) says; they begin a run of their own.

Not done: the squares between leader dots and at a soft hyphen; marks in text boxes (not looked at in WP). Where two indents follow each other without text between them and
the tab stops are not the default ones, the second mark can stand at the wrong stop (the layout
tells where a left tab ends, not where an indent ends).

## Faults looked at on 2027-01-01

- **Force Page > None.** In live WP the dialog opens with None chosen even when the paragraph has
  a `[Force]` code, and OK with None leaves that code in the file (tried with the cursor in the
  paragraph and directly behind the code). wordexact's None does nothing too; it was no fault.
- **Select mode (F8).** In live WP, with "one two three four" and the cursor at its start, F8 and
  then `t` selected "One t", a further `r` "One two thr", Right one more character; Delete removed
  the selection. Enter changed nothing on a line with no hard return behind it. wordexact now
  extends the selection through the next occurrence of a typed character, and through the next
  hard return for Enter, instead of replacing the selection.
- **Paste Special > Unformatted** held for the next paste whenever that came. Now any command
  other than the paste it started ends it.
- **Tiled and cascaded frames** other than the active one were white. They now show their
  documents, drawn by wp-render at the size of the frame and kept until the document, its
  scroll position or the frame changes.
- **Letters in submenus.** With Insert > Endnote open, `p` went to Shape of the Insert menu and
  not to Placement; with Format > Paragraph open, `b` went to Labels and not to Border/Fill. The
  cause is in FLTK (`Fl_Widget::test_shortcut`, `fl_shortcut.cxx`): a typed letter is first
  compared exactly with the underlined letter of every item of every open menu, innermost first,
  and only if none matches is it tried again as a capital. An item whose underlined letter is a
  small one ("Sha_p_e", "La_b_els") in a parent menu therefore wins over an item with that letter
  as a capital in the open submenu. WP's letters cannot be changed and the comparison is inside
  the bundled FLTK, so this is not repaired; the arrow keys reach every item.

## Keys pressed in live WP

The menus show only some of the keys. Each key below was pressed in the running program
(`xdotool key`), and the result was read from the window that opened, from a capture, or from the
codes of the document saved afterwards. "No effect seen" means no window opened and no code was
written in a document with one line of text.

| Key | WP 8.1 for Linux |
|---|---|
| F1 | Help (starts `hyperhelp`) |
| F2, Ctrl+F2, Ctrl+F | Find and Replace Text |
| F3 | Save As |
| F4 | Open |
| F5 | Print |
| F6 | Bold |
| F7 | Indent (`[Hd Left Ind]`) |
| F8 | Select mode (`[Select]` in Reveal Codes) |
| F9 | Font |
| F10, Shift+F3 | Save (the Save As dialog for an unnamed document) |
| F11 | Insert Image |
| F12 | Create Table |
| Shift+F4, Ctrl+T | a new document |
| Shift+F5 | Zoom to the full page, and back |
| Shift+F6, Shift+F7 | Center line (`[Hd Center on Marg]`) |
| Shift+F9 | Merge |
| Shift+F10, Alt+F10, Shift+Ctrl+F10 | Play Macro |
| Ctrl+F1 | Spell Checker |
| Alt+F1, Shift+Ctrl+F1 | Thesaurus |
| Alt+Shift+F1 | Grammatik |
| Alt+F3, Shift+Ctrl+F3 | Reveal Codes on and off |
| Alt+Shift+F3 | Ruler on and off |
| Ctrl+F4 | Close |
| Ctrl+F5 | Draft view |
| Alt+F5, Shift+Ctrl+F5 | Page view |
| Ctrl+F6 | Other Codes |
| Alt+F6, Shift+Ctrl+F6, Alt+F7, Shift+Ctrl+F7 | Flush Right (`[Hd Flush Right]`) |
| Alt+Shift+F7 | Decimal tab |
| Ctrl+F8 | Margins |
| Alt+F8, Shift+Ctrl+F8 | Style List |
| Ctrl+F9 | Generate |
| Alt+F9, Shift+Ctrl+F9 | Sort |
| Ctrl+F10 | Record Macro |
| Ctrl+F11 | Horizontal line |
| Alt+F11, Shift+Ctrl+F11 | Text box (opens the Text Box Editor) |
| Ctrl+A | Select all |
| Ctrl+B, Ctrl+I, Ctrl+U | Bold, Italic, Underline |
| Ctrl+L, Ctrl+R, Ctrl+E, Ctrl+J | Justification Left, Right, Center, Full |
| Ctrl+D | the date as text |
| Ctrl+G | Go To |
| Ctrl+H | Outline: the paragraph becomes a numbered item |
| Ctrl+N | a new document window |
| Ctrl+P | page number code (`[Pg Num]`) |
| Ctrl+Q | Find QuickMark ("Bookmark not found" when none is set) |
| Shift+Ctrl+Q | Set QuickMark |
| Ctrl+W | Symbols |
| Ctrl+Z | Undo |
| Shift+Ctrl+Z | Undelete |
| Shift+Ctrl+B | a bullet paragraph |
| Shift+Ctrl+S | Save All (the Save As dialog for an unnamed document) |
| Ctrl+O, Ctrl+Y, Shift+Ctrl+P | not bound: WP looks for a macro `ctrlo.wcm`, `ctrly.wcm`, ... and reports "File not found" |
| Shift+F2, Shift+F8, Shift+F11, Shift+F12, Ctrl+F3, Ctrl+F12, Alt+F2, Alt+F12, Ctrl+K, Shift+Ctrl+F2, Shift+Ctrl+F12, Alt+Shift+F5, Alt+Shift+F6, Alt+Shift+F9 | no effect seen |
| Ctrl+F7 | no effect seen in the middle of a line (the menu names it Hanging Indent) |
| Shift+F1 | not known: `xwp` ended shortly after it under `Xvfb`, twice |

Alt+F*n* and Shift+Ctrl+F*n* did the same thing for every *n* tried (1, 3, 5, 6, 7, 8, 9, 10, 11).
Not pressed: Shift+Ctrl+F4 (Exit, from the Program menu) and Ctrl+S, Ctrl+X, Ctrl+C, Ctrl+V (shown in the menus).
