# Third-Party Notices

`wordexact` itself is licensed under either [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option. The programs built from this repository also include the software below. Fonts and word lists bundled in the source tree carry their own licence file next to the asset.

## FLTK

wp-gui is based in part on the work of the FLTK project (https://www.fltk.org).

FLTK is statically linked under the GNU Library General Public License, version 2, with the FLTK static-linking exception (`COPYING` in the `fltk-sys` crate sources). The Rust bindings (`fltk`, `fltk-sys`, `cfltk`) are MIT licensed, copyright (c) 2019-2021 Mohammed Alyousef and the fltk-rs Authors.

FLTK bundles, depending on platform: libpng (PNG Reference Library License), zlib (zlib License), the Independent JPEG Group's library (this software is based in part on the work of the Independent JPEG Group), nanosvg (zlib License), and `xutf8` / `lcUniConv` (Free Software Foundation, MIT-style).

## FreeType

Portions of this software are copyright (c) 1996-2023 The FreeType Project (https://freetype.org). All rights reserved.

FreeType 2.13.2 is statically linked under the FreeType License (FTL). The `freetype-sys-nopng` binding is MIT licensed, copyright (c) 2014 PistonDevelopers.

## TeX Gyre fonts

wp-render compiles in 12 Type 1 faces from the TeX Gyre collection (Termes, Heros and Cursor) by B. Jackowski and J. M. Nowacki on behalf of the TeX user groups. They are used when no other Type 1 font is installed, and may be embedded in exported PDF and PostScript files. They are licensed under the GUST Font License, an instance of the LaTeX Project Public License 1.3c. A binary release must ship the `README.md`, `GUST-FONT-LICENSE.txt` and `LPPL-1.3c.txt` files from `crates/wp-render/assets/fonts/tex-gyre/`.

## SCOWL word list

The built-in English spelling list is derived from SCOWL (Spell Checker Oriented Word Lists), copyright Kevin Atkinson and others (full notices in the file below). A binary release must ship `crates/wp-core/assets/spell/LICENSE.scowl`.

## Rust crates

These crates are linked into `wp-gui` or `wp-cli` on at least one of the seven Linux and Windows targets. Packages carry their full texts in `THIRD_PARTY_LICENSES.txt`. The list is written from `Cargo.lock` by `packaging/licenses.py write`, and `packaging/licenses.py check` fails when it is out of date. Crates that only build or test the programs are not listed.

The Rust standard library is part of every Rust program. It is licensed under MIT or Apache-2.0, copyright (c) The Rust Project Contributors (https://github.com/rust-lang/rust/blob/master/COPYRIGHT).

<!-- crates: written by packaging/licenses.py -->
| Crate | Version | Licence |
|---|---|---|
| adler2 | 2.0.1 | 0BSD OR MIT OR Apache-2.0 |
| adler32furious | 0.1.2 | MIT OR Apache-2.0 |
| anstream | 1.0.1 | MIT OR Apache-2.0 |
| anstyle | 1.0.15 | MIT OR Apache-2.0 |
| anstyle-parse | 1.0.1 | MIT OR Apache-2.0 |
| anstyle-query | 1.1.6 | MIT OR Apache-2.0 |
| anstyle-wincon | 3.0.12 | MIT OR Apache-2.0 |
| bitflags | 2.13.3 | MIT OR Apache-2.0 |
| cfg-if | 1.0.5 | MIT OR Apache-2.0 |
| clap | 4.6.10 | MIT OR Apache-2.0 |
| clap_builder | 4.6.10 | MIT OR Apache-2.0 |
| clap_lex | 1.1.2 | MIT OR Apache-2.0 |
| colorchoice | 1.0.6 | MIT OR Apache-2.0 |
| crc32fast | 1.5.6 | MIT OR Apache-2.0 |
| crossbeam-channel | 0.5.17 | MIT OR Apache-2.0 |
| crossbeam-utils | 0.8.23 | MIT OR Apache-2.0 |
| fdeflate | 0.3.7 | MIT OR Apache-2.0 |
| flate2 | 1.2.0 | MIT OR Apache-2.0 |
| fltk | 1.5.24 | MIT |
| fltk-sys | 1.5.24 | MIT |
| freetype-sys-nopng | 0.24.0 | MIT |
| is_terminal_polyfill | 1.70.2 | MIT OR Apache-2.0 |
| itoa | 1.0.19 | MIT OR Apache-2.0 |
| memchr | 2.8.4 | Unlicense OR MIT |
| miniz_oxide | 0.8.9 | MIT OR Zlib OR Apache-2.0 |
| miniz_oxide | 0.9.1 | MIT OR Zlib OR Apache-2.0 |
| once_cell | 1.21.4 | MIT OR Apache-2.0 |
| once_cell_polyfill | 1.70.2 | MIT OR Apache-2.0 |
| png | 0.18.1 | MIT OR Apache-2.0 |
| serde | 1.0.230 | MIT OR Apache-2.0 |
| serde_core | 1.0.230 | MIT OR Apache-2.0 |
| serde_json | 1.0.157 | MIT OR Apache-2.0 |
| simd-adler32 | 0.3.10 | MIT |
| sirocco | 0.4.3 | MIT OR Apache-2.0 |
| strsim | 0.11.1 | MIT |
| thiserror | 2.0.27 | MIT OR Apache-2.0 |
| utf8parse | 0.2.2 | Apache-2.0 OR MIT |
| windows-link | 0.101.0 | MIT OR Apache-2.0 |
| windows-sys | 0.101.0 | MIT OR Apache-2.0 |
| zlib-rs | 0.6.10 | Zlib |
| zmij | 1.0.23 | MIT |
<!-- end of crates -->
