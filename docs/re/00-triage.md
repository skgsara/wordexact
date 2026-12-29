# Phase 0 Binary Triage — WordPerfect 8.1 for Linux (`xwp`)

Clean-room technical triage of the extracted `wp-full_8.1-12_i386.deb` and Corel font packages (`fonts-16_1.0-5.deb`, `fonts-69_1.0-4.deb`, `fonts-115_1.0-4.deb`) from Corel Linux 1.2 Deluxe.
No proprietary binaries, fonts, or decompiled source dumps are stored in Git.

## 1. Main Executable (`xwp`)

- **Launcher wrapper:** `/usr/bin/xwp` — POSIX shell script setting `PATH=/usr/lib/wp8/wpbin:/usr/lib/wp8/shbin10:/bin:/usr/bin:/usr/X11R6/bin` and running `exec xwp "$@"`.
- **Binary:** `/usr/lib/wp8/wpbin/xwp` (7.8 MB, build timestamp `Nov 2 1999`, MD5 recorded by Ghidra: `eeb298aa97f145f48829fc0193aa2135`).
- **`file`:** `ELF 32-bit LSB executable, Intel 80386, version 1 (SYSV), dynamically linked, interpreter /lib/ld-linux.so.1, stripped, too many notes (256)`
- **Entry point:** `0x0804b210` (image base `0x08048000`).
- **Dynamic dependencies (`readelf -d`):**
  - `INTERP`: `/lib/ld-linux.so.1`
  - `NEEDED`: `libm.so.5`, `libc.so.5`
  - **Key architectural fact:** X11 (`libX11`, `libXt`) and OSF/Motif (`libXm`) are **statically linked** directly into the 7.8 MB `xwp` binary.
  - `wpbin/` bundles its own copies of `libc.so.5.4.46` (601 KB) and `libm.so.5.0.9` (33 KB) with symlinks `libc.so.5` and `libm.so.5`.
- **Host 64-bit `ldd`:** reports `not a dynamic executable` (expected for 32-bit `libc5` ELF32 binaries on x86_64 without multiarch loader). Use `readelf -l -d` for authoritative dependency inspection.
- **Symbols (`nm` / `nm -D`):**
  - `nm`: `no symbols` (static symbol table stripped).
  - `nm -D`: **237** dynamic symbols (`accept`, `access`, `calloc`, `fopen`, `open`, `read`, `write`, `__ctype_*`, `_IO_stdin_/stdout_/stderr_`, etc.).
- **Ghidra analysis:** See [01-symbols.md](01-symbols.md) (25,887 functions discovered; 426 named including libc/PLTs, 25,461 `FUN_*`; 209 `<EXTERNAL>` imported symbols).

## 2. Companion Binaries (`wpbin/` & `shbin10/`)

Across the extracted `wp81/` tree there are **54** ELF binaries (`libc5` ELF32 executables and bundled shared libs). Notable components:

- **`usr/lib/wp8/wpbin/`:** `xwp` (7.8 MB), `xwpdraw` (4.0 MB), `xwpsahlp` (31 KB), `libc.so.5.4.46`, `libm.so.5.0.9`.
- **`usr/lib/wp8/shbin10/`:**
  - Font & runtime helpers: `wpfi` (303 KB, builds `shlib10/wp.drs`), `wpexc` (154 KB, exception/crash handler spawned by `xwp`), `wpformat` (2.6 MB).
  - `.wpd` / format converters: `cvt` (1.2 MB), `inwp5`, `inwp6` (186 KB), `outwp5`, `outwp6` (226 KB), `inww`/`inww6`/`inww8`, `outww`/`outww6`, `infr`/`outfr`, `inil4`/`inil5`/`outil`, `outwmf`/`outwwmf`.
  - Printing / UI tools: `wprint`, `wpp`, `wppq`, `wppx`, `wpsputl`, `xwppmgr`, `xwpspell`, `xwpthes`, `xwpfi`, `xwpdest`, `xwpgmk5`, `hyperhelp`.
  - `wpformat`, `xwpdraw`, `inwp6`, `outwp6`, `wpfi`, and `wpexc` all share `INTERP /lib/ld-linux.so.1` and `NEEDED: [libm.so.5, libc.so.5]`.

## 3. Notable `strings` Findings on `xwp`

- **Version banners:** `Corel WordPerfect 8`, `Corel WordPerfect 8.1`, `This is the WordPerfect 8.1 graphical interface.`
- **Embedded SCCS source identifiers (896 unique `@(#)` strings):** reveals internal modular architecture, including:
  - `@(#) cvtwpu.c 1.3 10/27/98 17:49:22` (WPU unit conversion!)
  - `@(#) bartable.c 1.35`, `@(#) action.c 1.2`, `@(#) backup.c 1.2`, `@(#) brsio.c 1.4`
  - Box/layout modules: `bxbrdr.c`, `bxcache.c`, `bxcaptn.c`, `bxcustom.c`, `bxline.c`, `bxmouse.c`, `bxpos.c`, `bxrule.c`, `bxsize.c`, `bxstyle.c`, `bxtxt.c`
  - Compound/file modules: `cfm2.c`, `cfmds.c`, `cfmfl.c`, `cfmlkdoc.c`, `cfmlnk.c`, `cfmql.c`, `addenc6.c`, `buf2struc.c`
- **Action tokens (`WP_AFTKN_*`):** **164** unique embedded token names (e.g., `WP_AFTKN_ATTR_SIZE_RATIO_p`, `WP_AFTKN_CHAR_INPUT_p`, `WP_AFTKN_CODE_PAGE_p`, `WP_AFTKN_DELAY_CODES_p`, `WP_AFTKN_BOX_CREATE_p`, `WP_AFTKN_DOCSUM_*`).
- **Motif/Xt translation bindings:**
  - `~c ~s ~m ~a <Key>F6:attributeOn(BOLD)`
  - `~c ~s ~m ~a <Key>F7:attributeOn(ITALICS)`
  - `<Configure>:revealResizeCallback(RevealScreen)`
- **Supported CLI flags observed:** `-bw`, `-display`, `-fontSize`, `-geometry`, `-lang`, `-macro`.
- **Hard-coded runtime paths:** `/usr/X11R6/lib/X11/fonts/Type1/`, `/usr/X11R6/lib/X11/locale`, `/usr/X11R6/lib/X11/XKeysymDB`, `.wprc/.wp8x.set`, `WP8ISRUNNING`.

## 4. `.wpd` Sample Prefix Headers

All sample files in `usr/lib/wp8/samples/` and `wpbin/license.wpd` begin with magic `FF 57 50 43` (`\xFFWPC`). First 16 bytes observed:

| File | `doc_area_ptr` (LE u32) | `product_type` | `file_type` | `major` | `minor` | `enc_key` (LE u16) | Bytes 14–15 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| `samples/address` | `0x052d` (1325) | 1 | 10 | 2 | 0 | 0 | `00 02` |
| `samples/draft.wpg` | `0x0010` (16) | 1 | 22 | 1 | 0 | 0 | `00 00` |
| `samples/form.ltr` | `0x2a75` (10869) | 1 | 10 | 2 | 0 | 0 | `00 02` |
| `samples/letter` | `0x7157` (29015) | 1 | 10 | 2 | 0 | 0 | `00 02` |
| `samples/newsletter` | `0x7f7a` (32634) | 1 | 10 | 2 | 0 | 0 | `00 02` |
| `samples/outline` | `0x095a` (2394) | 1 | 10 | 2 | 0 | 0 | `00 02` |
| `samples/report` | `0x18a7` (6311) | 1 | 10 | 2 | 0 | 0 | `00 02` |
| `samples/tables` | `0x07be` (1982) | 1 | 10 | 2 | 0 | 0 | `00 02` |
| `wpbin/license.wpd` | `0x2489` (9353) | 1 | 10 | 2 | 1 | 0 | `00 02` |
| **Fresh WP 8.1 save (`oracle_sample.wpd`)** | **`0x03c4` (964)** | **1** | **10** | **2** | **1** | **0** | **`00 02`** |

> **Format note for Phase 1:** Bytes 14–15 are `00 02` in every WP 6/7/8 document (`.wpd`) observed here (including `oracle_sample.wpd`), whereas `wp-core::wpd::write_header` currently writes `00 00`. Update and cross-check this field when implementing prefix index packets in Phase 1.

## 5. Font & Printer Driver Inventory

- **Type 1 fonts (`.pfb` / `.afm`):** **505 `.pfb`** and **504 `.afm`** total:
  - `usr/X11R6/lib/X11/fonts/Type1/`: 504 `.pfb`, 503 `.afm` (Corel Bitstream/WP families including `wpco*`, `wphv*`, `wpro*`, `wpbd*`, `wpbs*`, `wpcs*`, `wpsy*`, plus numeric Corel families; note case-duplicate `.pfb`/`.PFB` pairs from `fonts-16`/`fonts-115`).
  - `usr/lib/wp8/shlib10/`: `wpco____.pfb` and `.afm`.
- **Bitmap screen fonts:** `usr/lib/wp8/shlib10/fonts/` contains **210 files** (`.bdf`/`.pcf` + `fonts.dir`) for WordPerfect character sets (`wc*`, `wh*`, etc.).
- **Printer drivers (`.prs`):** `usr/lib/wp8/shlib10/default.prs` (84 KB) and `pssave.prs`.
- **Font resource file (`wp.drs`):** Built by `shbin10/wpfi` (`wp-full` `postinst`). Under native Docker execution it generated a **796 KB** `shlib10/wp.drs` with zero errors.

## 6. Headless `Xvfb` Oracle Findings & Quirks

### Runtime Requirements Discovered
1. **Runtime `.deb`s from Corel Linux 1.2 ISO** (extracted into gitignored `reference/sysroot/`):
   - `ldso_1.9.11-9.deb` (`/lib/ld-linux.so.1.9.11`)
   - `libc5_5.4.46-3.deb`
   - `xlib6_3.3.6-2.99.slink.1_i386.deb` (`/usr/lib/libc5-compat/*`)
   - `xlib6g_3.3.6-2.99.slink.1_i386.deb` (`/usr/X11R6/lib/X11/locale/*`, `XKeysymDB`)
   - `xpm4.7_3.4j-0.6.deb`
2. **Host X11 bitmap fonts:** `xfonts-base`, `xfonts-75dpi`, `xfonts-100dpi` (plus `shlib10/fonts` and Corel `Type1/` via `Xvfb -fp`).
3. **`wp.drs` generation:** Running `mkfontscale && mkfontdir` on `Type1/` and executing `/usr/lib/wp8/shbin10/wpfi` generates the 796 KB `shlib10/wp.drs`.

### Critical Quirk: `overlayfs` + `libc5` `getcwd()` Failure (`SIGSEGV` at `0x0866613f`)
- **Symptom:** Running `xwp` under `qemu-i386 -L reference/sysroot` crashed immediately with `SIGSEGV` (`si_addr=0x00000027`, `eip=0x0866613f`, `XtSetSensitive(NULL, FALSE)`).
- **Root cause:**
  1. `0x0866613f` is called from `0x0815e38c` (the mandatory first-run `FilePreferences_s` dialog) when global bitmask `0x880d6c4 != 0` (invalid default directories).
  2. Linux `overlayfs` returns `st_ino != parent d_ino` (`265 != 655466`), breaking 1997 `libc5` userspace `getcwd()` (which walks `..` via `getdents`).
  3. Under `qemu-i386 -L "$SYSROOT"`, `lstat("/")` is also translated to `$SYSROOT` (`st_ino=4880`), while walking `..` reaches host `/` (`st_ino=2`), so `getcwd()` never terminates cleanly even from `/dev/shm`.
- **Clean solution:** Because the host kernel enables `CONFIG_IA32_EMULATION=y`, running native 32-bit `xwp` inside an ephemeral `debian:bookworm-slim` Docker container with `reference/sysroot/` pieces bind-mounted at `/` paths and `--tmpfs /work` + `--tmpfs /home/wp` (sharing host `Xvfb` via `/tmp/.X11-unix`) fixes `getcwd()` completely and runs at full native speed. Packaged in `scripts/run_wp81_xvfb.sh`.

### Verified Headless `.wpd` Open / Save Round-Trip
- **Open sample:** `xwp -display :77 /out/letter.wpd` rendered the full `ECO SERVICES` sample document cleanly (colors, graphics, Courier 10cpi, spell-check underlines, menus, toolbars, status bar).
- **Create, Reveal Codes, & Save:** Clicked canvas, typed `Hello from WP 8.1 oracle`, pressed `Alt+F3` (displayed `[Open Style: InitialStyle] [HRt] [HRt] [Left Tab]x4 Hello◇from◇WP◇8.1◇oracle` with red cursor), pressed `Ctrl+s`, saved `/work/oracle_sample.wpd` (1,165 bytes).
- **Header check (`wp-cli info --wpd`):**
  ```json
  "wpd_header": {
    "doc_area_ptr": 964,
    "product_type": 1,
    "file_type": 10,
    "major_version": 2,
    "minor_version": 1,
    "encryption_key": 0
  }
  ```
- **Re-open check:** Re-opened `oracle_sample.wpd` in a fresh `xwp` container with `Alt+F3`; confirmed identical text and Reveal Codes stream rendered cleanly.
