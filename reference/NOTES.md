# Reference Lab Notes (Local Only — Never Commit Assets)

> **Hard Rule:** Everything under `/reference/` except this `NOTES.md` file is gitignored.
> Never commit Corel Linux ISOs, `.deb` packages, `xwp` binaries, Type 1 fonts (`.pfb`/`.afm`),
> or Ghidra project databases (`*.rep`, `*.gpr`).

## 1. Acquiring Reference Binaries & Fonts

Run from the repository root:

```bash
./scripts/setup_reference.sh
```

Or pass an already-downloaded ISO:

```bash
./scripts/setup_reference.sh --iso /path/to/corel_linux_1.2.iso
```

Source archive:
- `https://archive.org/details/corel_linux_1.2` (Corel Linux 1.2 Deluxe)
- Expected file: `reference/iso/corel_linux_1.2.iso`
- SHA-1: `0986af734e505d11a9e30afc5a78c5199522e6d7`
- Extracted packages (`reference/debs/` -> `reference/wp81/`):
  - `wp-full_8.1-12_i386.deb`
  - `fonts-16*.deb`
  - `fonts-69*.deb`
  - `fonts-115*.deb`

## 2. Running the Native `libc5` Binary in `Xvfb` (Live Oracle)

WordPerfect 8.1 for Linux (`xwp`) is a 32-bit `i386` binary linked against legacy `libc5` and X11 libraries.
To run it on modern Debian/Ubuntu systems (including inside the devcontainer with `i386` multiarch enabled),
follow the compatibility setup documented at:

- **https://xwp8users.com** (maintained by Peter Stone — `wp81gen.htm`, `wp81script.htm`, `wp81else.htm`)
  - Provides the `wp-utils` compatibility package/scripts supplying the `libc5` / `ldso` runtime shims and font setup.

Planned headless oracle workflow for Phase 0 & Phase 4 differential testing:

```bash
# Launch Xvfb virtual display, run xwp, drive input via xdotool, capture screenshots via import
xvfb-run -a -s "-screen 0 1024x768x24" /path/to/xwp
# Capture & pixel-diff using ImageMagick:
#   import -window root reference_wp81.png
#   compare -metric AE reference_wp81.png wordexact_out.png diff.png
```

## 3. Reverse Engineering / Ghidra Storage

Store all Ghidra projects strictly inside `/reference/ghidra/` so `*.rep/` and `*.gpr` never enter Git.
Run headless analysis with `analyzeHeadless` (requires `JAVA_HOME` pointing to OpenJDK 21):

```bash
mkdir -p reference/ghidra
# Example:
# analyzeHeadless reference/ghidra wp81 -import reference/wp81/usr/lib/wp8/wpbin/xwp ...
```

Record clean-room findings, binary triage logs (`file`, `ldd`, `nm`, `strings`), symbol maps,
and `.wpd` format notes in `docs/re/`.
