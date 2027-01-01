# The File menu, file converters, spreadsheets and the control window

Everything here was looked at in live WP 8.1 for Linux on 2027-01-01 (`xwp` in Docker under `Xvfb`)
and then built. What was not checked says so.

## File formats

### What WP lists

Save As lists 33 formats: Ami Pro 1.2, 1.2a, 1.2b, 2.0, 3.0; Applix Words 4.0; ASCII Delimited Text,
ASCII Generic Word Processor, ASCII Text; FrameMaker 3, 4, 5 (MIF); Interleaf 3.1, 4.0 (cx, ps), 5.0;
ISO Latin Generic Word Processor, ISO Latin Text; Kermit; MS Word for Windows 2.0, 2.0a, 2.0b, 2.0c,
6.0/7.0; Navy DIF; PostScript; RTF; WordPerfect 4.2, 5.0, 5.1/5.2, 6.x/7/8; WPG 1.0, 2.0. Open adds
MS Word 4.0, 5.0, 5.5 (DOS), MS Word 97, Island Write, WordPerfect for the Macintosh, HTML, pictures
and "Line Feed -> SRt" forms of the texts. WordStar is in neither list; only the macro language knows
its name.

### What wordexact reads and writes

| Format | Reads | Writes | Module of `wp-core` |
|---|---|---|---|
| Word 97 to 2003 and Word 6/95 `.doc` | yes | no | `exchange/doc97.rs` |
| Word 2007 and later `.docx` | yes | yes | `exchange/docx_in.rs`, `docx_out.rs` |
| RTF | yes | yes | `exchange/rtf_in.rs`, `rtf_out.rs` |
| HTML | yes | yes, one file or a page with a directory of pictures | `exchange/html_in.rs`, `html_out.rs` |
| WordPerfect 5.1, 5.0, 4.2 | yes (older work) | yes | `exchange/wp5_out.rs` |
| ASCII Text, ISO Latin Text | yes | yes, an end behind every line | `exchange/text.rs` |
| the two Generic Word Processor texts | yes | yes, an end for a paragraph | same |
| ASCII Text (Line Feed -> SRt) | yes | (WP has it for reading only) | same |
| ASCII Delimited Text | yes, as merge data | yes | same |
| WordStar 3 to 7 | yes, by its published description; no WordStar was there to check with | no | `exchange/wordstar.rs` |

Readers fill one model (`Flow`: sections, paragraphs, tables, notes, pictures), and `build.rs` makes
codes of it; `flow.rs` goes the other way for the writers. So a feature is done once. The codes are
the ones WP's own converters use: Left Margin Adjust and First Line Indent for indents, Advance for
space in front of a paragraph, Paragraph Spacing behind it, a relative Tab Set for each list.

Not written: pictures, lines, comments, links and borders of paragraphs in WP 5.1, 5.0 and 4.2;
tables in 5.0 and 4.2 (text with tabs); columns in 4.2. WP 8.1 writes letters of Latin 1 as `E1 xx E1`
in 4.2 files. WordPerfect 4.2 for DOS would take `xx` for a letter of the PC's set. wordexact does as
WP 8.1 does, and reads it the same way: a letter is always three bytes, also where `xx` is `E1`
itself (`á`), `E2` in a note or `D1` in a header. A date is `EB`, the format in 30 bytes, `EB`.

Delimited text holds all of a document, as in WP: a record for each paragraph and each row of a table.

Not built, and why:

- Ami Pro, Applix, FrameMaker, Interleaf, Island Write, Navy DIF, Kermit, MS Word for DOS, Word for
  Windows 2: no program of today makes or needs them, and there are no files here to check a reader
  with. WP's own filters for them are old commercial libraries that now ask for a password.
- Writing `.doc`: RTF and `.docx` open in every Word, and the format is large. Save As under such a name
  writes a WordPerfect file, as the list of the dialog says and as WP does.
- Writing WPG, and reading pictures as documents: Insert > Graphics reads the pictures.

### Compared with WP's import

`scripts/wp_import_reference.py FILE... --out DIR --compare` has WP import each file, counts its pages,
and sets its codes beside ours. Two things had to be helped:

- WP's filters (`inww8` and others, for libc5) fail on a kernel of today. The script makes copies whose
  zeroed memory ends at a page and starts them without random addresses. Nothing in them is changed.
- The Word 97 filter takes only files laid out as Word 97 does. `word97()` rearranges LibreOffice's.
  Inside `xwp` the filter refuses with "No Password"; called by itself it works, but replaces some
  letters ("demo"). Words are therefore compared by their lengths.

`tests/exchange/rich.fodt` is our own text with every feature; LibreOffice made the other files.

| File | Words, ours / WP | Pages, ours / WP | Notes | Tables | Differences |
|---|---|---|---|---|---|
| `rich.doc` | 236 / 228 | 3 / 3 | 2 / 2 | 1 / 0 | WP drops list numbers, tables, headings and most alignment |
| `rich.rtf` | 236 / 231 | 3 / 4 | 2 / 2 | 1 / 3 | WP cuts the table in three and drops headers |
| `rich.html` | 243 / 411 | 4 / 2 | 2 / 0 | 1 / 1 | WP shows the style sheet as text |

A second set of files, made with python-docx and LibreOffice, and a file of the corpus went to WP in
the other direction: WP read our RTF, 5.1, 5.0 and 4.2 files with all words in place (3137 of 3137 in
the corpus file) and the same attributes. Its page counts were 7 for RTF and 4.2, as here, and 8 for
5.1 and 5.0, where wordexact has 6. The cause: paragraphs with indents within columns. WP turns their margins into
breaks (`D0 1A`) when it opens such a file, and does the same with its own 5.1 files. 24 more files
of the corpus were opened in LibreOffice as `.docx` and RTF: no word was missing.

Out and in again: `.doc` to WP codes to `.docx` or RTF and back gives the same 270 codes
(`crates/wp-core/tests/exchange.rs`). Our 5.1, 5.0 and 4.2 files were read back with WP's `cvt`: "File
converted without problems", with the text, attributes, fonts, notes, headers, columns and (5.1) the
table with its joined cells in place.

Word 6: WP's filter `outww6` wrote our sample as a Word 6 file without the compound file around it
(some letters changed, as above). wordexact reads its text, attributes, alignment, indents and tab stops.

25 files of the public corpus went through all writers and back. No word was lost; some
files gain the numbers of their lists, which are codes in WP and text elsewhere. 26 of them, as
`.docx`, were opened in LibreOffice: every one opened, and 14 had the same number of pages. The others have
more pages there, as it has no font like those of the files and takes a wider one.

Damaged files: `mutated_word_files_and_others_never_panic` changes bytes in files of each kind 150
times and writes the result in eight formats. A longer run outside the tests changed 46,000 files. Sizes
are bounded: 40 million letters for a document (a paragraph counts as 20), a million table cells, five
million elements of XML, and a fixed total for what a zip file may unpack to. An XML part or a spreadsheet above its
limit is refused, not cut. The worst small files found take up to 2.3 GB of memory (RTF of 27 MB).

## Internet Publisher, HTML and mail

WP's Internet Publisher (400 x 355) has New Web Document, Format as Web Document, Publish to HTML,
Browse the Web and Browser Preferences. Publish to HTML asks for the page and the directory of the
pictures (`page.htm.htg`). WP writes HTML 3.2: `FONT`, `MULTICOL`, grey pages, notes as links to a
list at the end. wordexact writes HTML 5 with a style sheet, and keeps notes as links, headings,
lists, tables with joined cells and the pictures. Browser Preferences is left out: the browser of the
system is used.

Send to > Mail: WP asks "Save ... and attach to mail?" and shows Send UNIX Mail (430 x 334) with From,
To, CC, BC, Subject, Message and Attachments, then hands it to `mail`. wordexact shows the same fields
without From and gives the message to the user's own mail program (`xdg-email`; `open` on a Mac; the
`mailto:` program on Windows, which takes no attachment). **It never sends**: the user does, there.
Checked only with a stand-in for `xdg-email`, which writes down what it was called with.

Send to > Novell GroupWise is grey in WP on a system without GroupWise, which is every system today.
It is left out.

## ExpressDocs

A template (`.wpt`) is a merge form. `GETSTRING(variable;prompt;title)` asks, `VARIABLE(name)` shows
the answer. Seven variables hold the Personal Info, which WP asks for at the first use: `wptName`,
`wptTitl`, `wptComp`, `wptAddr`, `wptCity`, `wptPhon`, `wptFax`. The text `*BEGIN*` marks where typing
begins, and the form ends with `CHAINMACRO(edocbeg.wcm)`, which goes there. The list shows the
Descriptive Name of each file.

wordexact has eleven templates of its own, made from short sources in `crates/wp-core/src/templates.rs`:
agenda, fax, invoice, two letters, memo, phone message, press release, report, resume, to do list.
WP 8.1 opens them as merge forms. Corel's are not included; they work when they are put into the
user's directory. No macro is run: wordexact finds `*BEGIN*` itself.

Six of them were put in the place of WP's own and run from WP's ExpressDocs dialog: it listed their
descriptions, and the letter asked its five questions, filled in the Personal Info and left the cursor at the mark. File Info
(WP: file name and description) changes the Descriptive Name of a template of the user.

## Version Control

Dialogs in WP: Version Control Save Current (the first time: Make first version permanent, Save file
to single location, Max number of Temp versions), Version Control Save (Permanent, Comment), Version
Control Retrieve (Perm, #, Date, Time, User, Comment), and Preferences. Save Current saves the document
first. Retrieve asks "Replace ... with this version?"; No opens the version as a new document.

The file is named after the whole path (`/work/letter.wpd`: `$work$letter$wpd.cv`) and is in the format
"Versions V2.0":

```text
"Versions V2.0 file" CR LF, 44 letters that are not checked, CR LF, 1A 00     68 bytes
35 bytes that hold addresses in WP's files; they are not read
u16 length, "No description"; 10 bytes that are not read
u16 most temporary versions; u16 number of versions; u16 number of the next; u32 0
each version: u16 length, comment; u16 length, user; u16 0; u16 number; u16 permanent;
   u32 DOS date and time; u32 place; u32 size; u32 size; 6 bytes that are not read
the files, whole
```

Checked both ways: wordexact reads WP's files (the layout comes from them), and WP listed and retrieved
versions from a file wordexact wrote, showed user and comment, and added a version of its own, which wordexact
listed with the others. WP shows the year counted from 1980, and writes wrong dates in
2027 itself (month 13). When there are more temporary versions than the limit, the oldest goes, as in WP.

Different from WP, so that nothing is lost: before a version replaces the document, changes in the window
can be saved, and then the state of the file becomes a permanent version if it was none. A new version
file has the access rights of the document. Two documents can have the same name of a version
file (`/a/b.c` and `/a.b/c`); wordexact puts a checksum of the path into the bytes WP does not read and
refuses a file that belongs to another document.

## Spreadsheet/Database

Import Data, Create Spreadsheet Link and Edit Spreadsheet Link are one dialog (297 x 301): Data Type
(Spreadsheet, Database grey, and for Import two delimited texts), Import As or Link As (Table, Text,
Merge Data File), Filename, Named Ranges, Range. Without a link, Edit Link says "Unable to find
spreadsheet link". Update asks "Update All Spreadsheet Links?". The options are Update on Retrieve and
Show Link Icons.

The codes of a link, in Reveal Codes `Link` on both sides:

```text
D4 3A  81 01 <packet>  23 00                          begin; 0x23 is the size of what follows
       4 bytes that hold an address   01              source: a spreadsheet
       01 table, 02 text, 03 merge data   02
       u16 letters with the zero, the range in UTF-16 ("A1:D4")
       u16 1; u16 top row, left column, 0, bottom row, right column, all from 0
       00 80 C0 01 E0 00
D4 3B  81 01 <packet>  00 00 C0 01 E0 00 42 00 00 00   end; 52 instead of 42 for merge data
```

The size in the first line is that of a range of five letters. The packet has type `07` and holds the
name of the file in UTF-16. **WP 8.1 for Linux writes eight bytes of rubbish there**, so its own links
find no file after a save ("File not found"). With the name written as wordexact does, WP shows the file
in Edit Link, lists its ranges, and updates the link.

wordexact reads CSV, WK1/WKS, XLS (Excel 2 to 2003) and XLSX, with number formats, dates, alignment,
column widths and named ranges, and uses the results stored with formulas. In WP only a WK1 file
was tried. WP shows 0.25 in the format 0.00% as `2.5e-`;
wordexact shows `25.00%`.

Macros: the window records `ImportSetSource (Spreadsheet!)`, `ImportSetDestination (WPTable!)`,
`ImportSetFileName`, `ImportSetRange` and `ImportDoLink ()`. WP 8.1 played the same lines and made the
same link. Update records `ImportDoUpdate ()`, which WP played as well. WP's macro language has no command
for Publish to HTML, so none is recorded; `FileSave` with a name in `.html` writes a page.

A linked path is not followed silently: links are read only on Update, on Edit, or on opening if the
user has set Update on Retrieve. Network shares, addresses with a scheme, `/dev`, `/proc`, `/sys`,
`gvfs` directories, directories and files above 64 MiB are refused (`sheet_link::link_file`). An update
that fails leaves the link and its cells as they are.

## The control window

| Command | What WP does | wordexact |
|---|---|---|
| Remote Open, Remote Save | asks for host and file and copies with `rcp` | the same with `scp`, which needs a key (there is no terminal for a password). Checked with a stand-in for `scp` only |
| Remote Window | a window on another X display | starts another wordexact there; X11 only. Not checked with a second machine |
| File Manager | the Open dialog as a window of its own | the same dialog |
| Printer Control | a window on WP's own print queue | the printers and jobs of the system (`lpstat`), and Cancel Job (`cancel`); printers only on Windows |
| Print Document | prints the document in front at once, without a dialog | the same |

## The file dialog

The menus of WP's dialog, all built: Files (Move/Rename, Copy, Delete, Change Mode, Print File(s),
Versions, Other Directory, Create Directory), Display (Show File View, WP Descriptive Names, Dot Files,
Change File Manager Setup), Search (QuickFinder, First Page, Entire Document, Undo Search). QuickFinder
reads the files themselves; WP's index is not built. No file is written over without a question.

## Two calendar templates

`kalend_h.wpt` and `kalend_b.wpt` were reported as changed by a save. An unedited save gives the same
bytes. What differed was the third step of the check, a word typed into a table cell. The code of a
cell repeats its text behind gate `81` and its value behind `89`. WP 8.1, tried with the same file and
word, takes both out as soon as somebody types in the cell, and so does wordexact. The check now knows
this: 1153 of 1156 files pass. The other three: two style lists that end one byte after their index,
and `oz/attend.wpt`, where a word typed into the hidden prompt of a merge code takes away an end mark of
right-aligned text (`88`) in the line before it. That one is open.

## Checks

- `cargo test -p wp-core --test exchange --test spreadsheets --test decoder_fuzz`
- `scripts/test_file_menu_xvfb.py`: every dialog in the real window, with stand-ins for the programs
  that send, fetch or print
- `scripts/gate_phase11_unknown.py --only "sheet|template|import"`: WP opens what wordexact made
- `scripts/wp_import_reference.py FILE... --out DIR --compare`
