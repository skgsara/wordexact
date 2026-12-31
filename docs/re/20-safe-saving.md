# 20 — Safe Saving, Backups and Format Prompts

Behaviour observed in the live WP 8.1 reference binary (`xwp` in Xvfb) and how wordexact follows it.

## Observed in WP 8.1

| Situation | Live behaviour |
| --- | --- |
| Close a modified document | `Save changes to /work/old.wp?` with **Yes** (default), **No**, **Cancel**. |
| `Ctrl+S` on an opened WP 5.1 file | `File: old.wp was originally in WordPerfect 5.1/5.2 format. Save file in:` with **WordPerfect 6.x/7/8** (default), **WordPerfect 5.1/5.2**, **Other**, and OK / Cancel / Help. The file is unchanged until answered. |
| Original format chosen, then saved again | The question is asked again on every save. |
| WordPerfect 6.x/7/8 chosen | Same file name, WP 6-8 header; later saves do not ask. |
| Timed Document Backup | On, every 10 minutes, in `/tmp/` by default. File name `wp_bk<n>.<pid>_<user>`, mode `0600`. The user's document is not written. |
| Start after `kill -9` | `One or more backup files exist...` with **File Manager...** and **Continue**; controlled by "Show Timed Backup Files at Startup". |
| Original Document Backup | Off by default. The previous version is kept as `<name>BK!` (`old.wp` gives `old.wpBK!`) in the document's own folder, even with a Backup Directory set. |
| File replaced on disk while open, then `Ctrl+S` | Overwritten with no visible prompt. |

The format prompt was only observed for a WP 5.1 file, not for RTF, HTML or text files.

## wordexact

- **Writing files:** `wp_core::atomic_write` writes a temporary file in the same folder, syncs it and
  renames it over the target, so a failed or interrupted save leaves the old version intact. It
  follows symbolic links and keeps the permission bits and owner. Files with several hard links,
  or in a folder where no file can be created, are updated in place, writing the part that grows
  first. ACLs and extended attributes are not copied.
- **Save:** a file in any format other than WordPerfect 6/7/8 asks for the format. WP 4.2/5.x cannot
  be written, so that choice is shown disabled. Password-protected files stay protected; Save As
  in a format that has no password asks first.
- **Changed files:** Save compares the file with what the document last read or wrote (SHA-256).
  If another window or program changed it, it asks: Save As (default), Overwrite, Cancel. This is
  on purpose stricter than WP 8.1.
- **Preferences:** `~/.wprc/wordexact.ini` is loaded at the start unless `--prefs` names another
  file. A damaged file is reported and the defaults are used. `--dump-canvas` and
  `--smoke-exit-ms` runs ignore it.
- **Timed Backup:** copies go to the Backup Directory, or to `~/.wprc/backup` when none is set or it
  cannot be used. This differs from WP's `/tmp/`, which other users can list and which is often
  cleared at boot. A record and a lock file per running instance in `~/.wprc/backup` tell crashed
  instances from live ones.
- **Recovery:** the next start offers Open (default), Delete or Later. The document opens under
  "... (recovered)" and is never tied to the user's file: Save asks for a name. A complete backup
  that cannot be found (its drive is not connected) is reported and offered again next time.
- **Macro files:** the Macro Editor closes only after its text is written, and asks before it
  replaces a file it did not load. A recording that cannot be written can be saved elsewhere.
- **Subdocuments:** condensing with "save subdocuments" keeps everything in the existing file that
  the master does not hold (Document Summary, initial style, unknown packets).
  A subdocument stays expanded, and is reported, when its `[Subdoc End]` code is missing, when the
  same file is linked more than once and the copies differ, or when the file is not the version
  that was expanded. WP's `[Subdoc Begin]` code has no place for that version, so the first 16 hex
  digits of the SHA-256 of the file are kept in memory while the master is open. Once it was closed,
  the file is replaced only if expanding it again would give the text the master holds; any other
  file counts as changed. The GUI then offers to overwrite;
  elsewhere pass `overwrite_changed` (JSON) or `Overwrite: Yes!` (`MasterDocumentCondense`).
  When a master is opened, the files that match its expanded text are noted, so that later edits in
  the master are not taken for changes of those files.
  "Save subdocuments when condensing" is on by default, as both choices of WP 8.1's Condense dialog
  are. When it is off, a subdocument whose text is not in its file stays expanded and is reported;
  the GUI asks whether to save or discard it, elsewhere pass `discard_unsaved` (JSON) or
  `Discard: Yes!`.
- **Macros:** a failing `FileOpen`, `FileSave`, `ExportPdf`, `ExportPostScript`, `MergeRun`,
  `LabelsCreate`, `DocumentCompare`, `MasterDocumentExpand`, `MasterDocumentCondense` or `Print`
  ends the macro with an error unless `OnError` handles it. In the GUI, `FileOpen` and `FileNew`
  use a document window of their own. `FileSave` makes the Original Document Backup, keeps the
  document's password unless `Password: ""` is given, and fails if the file was changed by
  something else.

`scripts/test_safe_saving_xvfb.py` drives the real GUI through these cases, including a full
tmpfs and `kill -9`.

## Files that are not documents

Until 2026-12-31 any file that was not UTF-8 and held the bytes `0x9C` and `0x9D` (or `0x94` and
`0x95`), or began with `0xC0`, `0xCB`, `0xCE`, `0xD0` or `0xD8`, was opened as WP 4.2 text: a
366-byte TIFF, a PNG, a ZIP archive, random bytes and `/bin/ls` all came up as pages of odd
letters.

`convert::binary_file_kind` now names such files, and `import_document` refuses them with
"not a document: the file is a TIFF picture" unless the caller names a format:

- by their first bytes: TIFF, PNG, JPEG, GIF, BMP, PDF, ZIP, gzip, bzip2, 7-Zip, RAR, ELF, MZ,
  Mach-O, Java class files, and WordPerfect's own files of another kind (WPG graphics, product or
  file type other than a document);
- otherwise, if the file does not start with a UTF-16 mark and more than 2 % of its bytes are
  control bytes that neither text nor WP 4.2 uses. Valid UTF-8 is no excuse: a file of zero
  bytes is valid UTF-8.

WP 4.2 text is recognised by its structure, the one the importer walks: every function starts with
a byte from `0xC0` on and ends with the same byte at most 128 bytes later, and outside the
functions at most 1 % of the bytes are control bytes other than `02`, `09` to `0D`. Text in an old
code page ("Très bien") has no such pairs and is opened as plain text.

Checked: the six files of the audit and `/bin/ls` are refused; the three files of the corpus
without a header (two WP 4.2, one Macintosh WP 1) and all 286 old files still import
(`compare_real_files.py compare --sets legacy`: 0 import errors, text equal in 281 of 285 as
before). Tests: `resource_limits.rs`, module `not_documents`.

A killed save leaves its `.wxsave-<pid>-<n>.tmp` file behind until a later save in the same
directory finds it more than an hour old.

## Gate check with live WP

`python3 scripts/gate_phase10_live.py` lets the genuine `xwp` open each file, type a marker at
the end, save and close, and compares the text before and after with an independent reader. It
tries `tests/fixtures/*.wpd`, the same files after an edit and save in wordexact, and five
documents made with `wp-cli json` (outline with bullets and a counter, notes, a table, styles, all
together). Exit code 0 means every file was saved by WP with the marker once and no other change
of the text, or with nothing but note numbers added. Run of 2026-12-31: 33 of 33 files passed,
each saved in 2.4 to 2.9 s; the text was equal in 29, and in the 4 files made from the two old
fixtures with notes WP added the note numbers that older wordexact files lack
([18](18-native-outline-encoding.md), section 4).
