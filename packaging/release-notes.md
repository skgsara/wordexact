# wordexact, alpha

A word processor that reads and writes the files of WordPerfect 6 to 8, for Linux and Windows.

**This is an alpha. Keep a copy of every document that matters.** It is not a finished replacement
for WordPerfect 8.1. What is known to be open:

- Commands: a number of WordPerfect's menu commands are missing or simpler than the original.
  `docs/re/30-menu-inventory.md` in the source lists every one.
- Layout: most, not all, documents break into the same lines and pages as in WordPerfect 8.1.
- The page on the screen and in print is close to WordPerfect's, not identical.
- Files: real WordPerfect 6-8 files come through an unedited save unchanged in our tests, with one
  known exception (a heading that WordPerfect has not rewritten yet loses one code).
- macOS is not built yet.

`docs/STATUS.md` in the source has the figures behind these points and the full list of known
defects, and `ROADMAP.md` the open phases (11 to 15).

## Which file

| System | File |
|---|---|
| Debian, Ubuntu and relatives | `wordexact_*_amd64.deb` (`arm64`, `armhf`, `i386` for other processors) |
| Other Linux systems, glibc 2.31 or newer | `wordexact-*-linux-*.tar.gz` |
| Windows 10 and 11 | `wordexact-*-windows-*-setup.exe`, or the `.zip` to run without installing |

The Windows programs are not signed: Windows warns before it runs them. `SHA256SUMS` has the
checksum of every file.

wordexact is an independent project. It is not connected with the makers of WordPerfect and contains
none of their code, fonts or texts.
