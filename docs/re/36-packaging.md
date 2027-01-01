# Packages and releases

How the optimized programs are built and packaged, which systems they run on, how that is checked,
and what CI does in real windows. Everything is in `packaging/` and `.github/workflows/`.

## The release workflow

`.github/workflows/release.yml` runs when somebody starts it (`workflow_dispatch`) or pushes a tag
`v<version>`; the tag must be the version in `Cargo.toml`. It builds, packages, installs and uses the
programs. It never publishes: for a tag, or with the choice *create_draft*, it makes a **draft**
release with the 14 packages and `SHA256SUMS`, which only the owner can publish. If that version
is published already, it stops and leaves the files alone.

| Job | What it does |
|---|---|
| check | version and tag, licences |
| linux (4) | builds in a Debian bullseye container, makes `.deb` and `.tar.gz` |
| test-linux (4) | installs them in clean containers and uses them |
| windows (3) | builds with MSVC, checks the DLLs |
| windows-packages | makes `.zip` and setup programs of the three targets |
| test-windows (3) | installs, uses and removes with the setup program |
| draft-release | checksums and the draft |

## Linux

| | |
|---|---|
| Built in | `debian:bullseye`, glibc 2.31, GCC 10.2; i686, aarch64 and armv7 are cross-compiled there |
| Needs | glibc 2.30 or newer (read from the symbols), X11 libraries, fontconfig |
| Runs on | Debian 11 and newer, Ubuntu 20.04 and newer, and others with glibc 2.30; tested ones below |
| Variant | `no-pango` |

- `build.sh` takes Debian's packages from `archive.debian.org`: support for bullseye ended in 2026 and
  its security packages are gone from the normal servers. CMake 3.31.6 comes from Kitware with a
  checksum, because fltk-sys needs 3.28.
- `check_elf.sh` fails when a program needs a newer glibc than 2.31, loads a library that is not on
  its list (no Pango, Cairo, GLib or C++ runtime), or exports FreeType's symbols.
- **What the `no-pango` build loses.** FLTK then draws a label from one font only and does not shape
  text. A file name in Chinese, Hebrew or Arabic shows boxes in the title list and dialogs. Most
  interface fonts lack some of WP's symbols, so the Symbols dialog uses DejaVu Sans; 7 of the 89
  characters of set 4 are still boxes there. The page is not affected: wp-render draws it. The
  build with Pango loads 13 more libraries.
- `package.py` computes the dependencies of the `.deb` from the programs. The same input gives the
  same bytes. Installed names are `wordexact` and `wordexact-cli`.
- Both packages have a menu entry, an icon (drawn by `make_icons.py`, our own design), AppStream
  data, manual pages, the help pages and the licences. `wordexact.xml` adds `.wpt` and `.frm` to the
  system's type `application/vnd.wordperfect` and recognises documents without an extension.
- The `.tar.gz` has `install.sh`, which installs for one person or for all and removes again.

## Windows

- The setup program (NSIS, made on Linux) installs for the person who runs it, without an
  administrator, into `%LOCALAPPDATA%\Programs\wordexact`. It offers the program for `.wpd`, `.wpt`,
  `.wp`, `.wp5`, `.wp6` and `.frm`, and changes no choice the person has made. Removing it deletes only the
  files it brought.
- The release build links the C runtime statically (`static-crt`, `+crt-static`), so a clean Windows
  needs nothing else. The workflow reads the list of DLLs and fails otherwise.
- `wp-gui.exe` is a window program: no console opens with it. `--help`, `--version`, errors and the JSON of the
  test options still reach the command prompt it was started from, a file or a pipe
  (`console.rs`). Started from the desktop, an error is shown in a message box.
- Icon, version and manifest are written by the build script itself (`windows_resource.rs`), without
  a resource compiler or a new crate.
- The programs are not signed. Windows warns before it starts them.

A document that cannot be opened at the start (a password, a broken or missing file) no longer ends
the program: the window opens and asks for the password or shows the error. With `--macro` and
the test options it still ends with an error.

## Licences

`packaging/licenses.py check` fails when `THIRD_PARTY_NOTICES.md` does not match `Cargo.lock`, when a
crate has a licence that is not on its list, or no licence text. `write` updates the table, and
`bundle` collects the full texts for a package: 41 crates, the C and C++ libraries inside them, the
TeX Gyre fonts and the word list.

## CI (`ci.yml`)

- **gui-linux**: `scripts/run_gui_checks.py` runs the six window scripts in 32 parts, four at a time,
  each with an X server of its own. The servers run with `-noreset`: without it Xvfb starts anew when
  its last program ends, and a program that connects in that moment cannot open the display (7 of
  894 quick starts, 0 of 1159 with it).
- **package-linux**: licences, desktop files and shell scripts; the x86_64 package, installed on four
  systems.
- **Windows jobs**: `scripts/test_windows_gui.py` types into `wp-gui.exe` with real key events,
  formats, opens and closes the Font dialog, saves, ends the program with Shift+Ctrl+F4 and reads
  the file back with `wp-cli`.
- The dependencies of the native Linux and Windows jobs are cached (`Swatinem/rust-cache`, by target and
  `Cargo.lock`; our own crates are always built).
- The armv7 tests run with light optimization under QEMU (`opt-level = 1`); overflow checks and debug
  assertions stay on. That job took 38 minutes of the last run, which waits for it. In the lab the
  whole script now takes 11.5 minutes, with all 734 tests passed and its 82 digests equal to those
  of x86_64.

## Checked on 2027-01-01

| What | How | Result |
|---|---|---|
| Linux programs of 4 targets | `build.sh` in bullseye, `check_elf.sh` | all need glibc 2.30 and 6 to 13 libraries of the list |
| `.deb` x86_64 | `test_install.sh` on Debian bookworm and trixie, Ubuntu 22.04 and 24.04 | passed on all four |
| `.tar.gz` x86_64 | the same on trixie and Ubuntu 22.04, and into a directory named `a b&c\|100%` | passed |
| `.deb` i386 | the same on a 32-bit Debian bookworm | passed |
| `.deb` arm64 and armhf | installed in Debian bookworm, started under QEMU: typed, saved, read back, ended | worked |
| setup programs x86_64 and i686 | release builds for `*-pc-windows-gnu`, under Wine 9: installed with `/S`, `test_windows_gui.py`, installed again over it, removed; a file of the person's own stayed | worked |
| setup program aarch64 | made by NSIS, not run | made |
| window tests | `run_gui_checks.py` in a fresh clone | 32 parts, 0 failed |
| same input, same package | `package.py` run twice | equal SHA-256 for `.deb` and `.tar.gz` |
| metadata | `appstreamcli validate`, `desktop-file-validate`, `lintian` | no errors, but lintian's "embedded-library" for FreeType, libpng and libjpeg, which FLTK and wp-render bring |

`test_install.sh` installs only the package and what it names, looks for missing libraries, opens a
document, types, saves, reads the file with `wordexact-cli`, writes a PDF, checks the file type, the
program for it and the manual page, removes the package, and looks for anything left behind.

Not checked, because there is no GitHub runner, Windows or ARM machine in the lab: the workflows
themselves (only `actionlint` and `shellcheck`), the MSVC release build with the static runtime, `test_install.ps1`,
and the aarch64 and armv7 packages on real hardware.

## Commands

```bash
docker run --rm -v "$PWD:/src:ro" -v "$PWD/dist:/dist" debian:bullseye \
  bash /src/packaging/linux/build.sh x86_64 /dist/bin         # or i686, aarch64, armv7
python3 packaging/linux/package.py x86_64 dist/bin dist/packages
packaging/linux/test_install.sh dist/packages/*.deb           # four clean systems
python3 packaging/licenses.py check
python3 scripts/run_gui_checks.py --jobs 4
```
