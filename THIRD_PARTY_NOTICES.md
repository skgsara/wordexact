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

All other dependencies in `Cargo.lock` declare MIT, Apache-2.0, Zlib, 0BSD, Unlicense or Unicode-3.0 terms. A binary release must ship the full licence texts of the crates it contains (roadmap Phase 15); generate them from `Cargo.lock` for that build.
