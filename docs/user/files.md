# Files and formats
<!-- index: files; formats; file formats -->

## What can be opened
<!-- index: import; Microsoft Word; docx; WordStar; WordPerfect 5.1; WordPerfect 4.2; RTF; HTML; text files -->

- WordPerfect 6, 7, 8 and later documents (`.wpd`, `.wpt`, `.frm`), also with a password
- WordPerfect 4.2, 5.0 and 5.1, DOS and Mac
- Microsoft Word: `.docx`, and `.doc` of Word 6 to 2003 without a password
- Rich Text Format, HTML, and plain text
- WordStar (files whose name ends in `.ws`)
- Spreadsheets, with Insert > Spreadsheet/Database

## What can be saved
<!-- index: save in another format; export; Save Format -->

- WordPerfect 6/7/8, which keeps everything
- Microsoft Word (`.docx`), Rich Text Format and HTML, which keep the text, notes, tables, pictures and the common formatting
- WordPerfect 5.1, 5.0 and 4.2, without pictures; 5.0 and 4.2 also without tables
- ASCII and ISO Latin text: with an end behind every line, or one for a paragraph (Generic Word Processor); Unicode text; delimited text, with fields in quotes
- PDF and PostScript, with File > Export

## Your files are safe
<!-- index: disk full; file changed by another program; read-only; file open in two windows; data loss -->

- A document is first written to a new file beside the old one. The old file is replaced only when the new one is complete. If the disk is full, the old file stays as it was, and the document stays open.
- A file that is already open in another window opens as **(Read Only)**. Save then asks for another name.
- As in WordPerfect, Save does not notice what other programs did to the file: it replaces their changes without asking.
- Codes the program does not know are kept and written back unchanged.

## Backups
<!-- index: timed backup; backup; recovery; original document backup -->

- A document with changes is copied every few minutes to `.wprc/backup` in your home directory. After a crash, the next start offers it to you. The time is set in File > Preferences > Files.
- The same dialog has Original Document Backup: before the first save, the old file is kept beside the new one under its name with `BK!` at the end.

## Fonts
<!-- index: fonts, where they come from; fonts, missing -->

wordexact draws letters from Type 1 fonts (`.pfb` with `.afm`). Its own are like Times, Helvetica and Courier. A font the document names and the computer does not have is replaced by the one most like it; the name stays in the document. To add fonts, put their directory in the variable `WORDEXACT_FONT_DIR`, or start the program with `--font-dir`.
