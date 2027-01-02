# Phase 5 Milestone 3 — PostScript (DSC 3.0) & PDF 1.4 Export Engine

Clean-room specification, reverse-engineered WP 8.1 quirks, and verification results for **Phase 5 Milestone 3**: deterministic PostScript and PDF 1.4 export matching WordPerfect 8.1's exact page layout, Type 1 font embedding, full WinAnsi/CP1252 encoding, mixed page orientations, arbitrary RGB text color, stretched-space underlines, merged closed-path vector fills, `/PageLabels`, and Motif/CLI print-export controls.

---

## 1. Native WP 8.1 printing: genuine PostScript as the reference

WP 8.1 for Linux has no PDF export. Its own PostScript is the print reference, and it can be made
headless and repeatably with `scripts/wp_print_reference.py`. (Phase 5 M3 recorded native printing as a
dead end; that was wrong, see the cause below. The checks of that milestone compared wordexact's
PostScript with wordexact's PDF and with window captures, not with WP's print output.)

### 1.1 Programs
- `wprint -> wpformat -> wppx` do the printing; the printer is described by a `.prs` file that Print
  Manager (`xwppmgr`) extracts from one of the `wp60*.us.all` driver collections, and by
  `.wpc8x.set`, which lists the created printers and their destinations.
- Both files live in `.wprc/` of the directory WP was started in (measured: with `HOME=/home/wp` and
  the working directory `/work`, `xwp`, `xwppmgr` and `wprint` all used `/work/.wprc/`).
- Without `.wpc8x.set` `wprint -P <name>` answers `invalid option argument for -- P`.

### 1.2 Why Print Manager did not start (audit of 2026-12-31, reproduced there with gdb and strace)
- `xwppmgr` stops with `SIGSEGV`, `si_addr = 0x30`: it reads a field at offset 0x30 of a list
  pointer that is NULL.
- The pointer is NULL because the first `malloc` of the program fails. libc5 asks `brk` for an
  address that lies below the heap start a current kernel reports (the kernel aligns the start to a
  page; the old library computes it from the end of the program's data). `brk` then returns the old
  value, which the library takes as "no memory".
- `setarch -R` (no address randomization) alone does not help.

### 1.3 Recipe
1. **Private copy with one byte changed.** In a copy of `shbin10/xwppmgr` (SHA-256
   `28df2bb0...ae267`, 3,030,508 B) the byte at file offset `0xDE6A3` is changed from `0x14` to
   `0xF0`. It is the displacement of the conditional jump taken when that first request fails; with
   the new value the request is made again, and the second one succeeds. The copy is kept as
   `reference/print/xwppmgr` (gitignored, never committed) and is mounted over the original only
   inside the container that runs the one-time setup. Nothing else is changed, and `xwp`, `wprint`,
   `wpformat` and `wppx` are the original files.
2. **Create the printer once** (live `xwp` under Xvfb, started with `setarch -R`): File > Print (F5) >
   Select... > Printer Create/Edit... > Add... > "Passthru PostScript" (from `wp60ps02.us.all`) > OK
   (file name `passpost.prs`) > Setup... > Destination... > "Disk" > OK (file name `<doc>.dsk`) > OK
   > OK. Closing Printer Create/Edit writes `.wpc8x.set` (1,417 B); `passpost.prs` (24,285 B) was
   written when the driver was added. `wp_print_reference.py setup` clicks through these dialogs
   (about 45 s) and keeps the two files in `reference/print/wprc/`.
3. **Print headless.** In a fresh container without X and without Print Manager: copy the two files
   to `.wprc/` of the working directory and run
   `wprint -w -P "Passthru PostScript" file.wpd`. The PostScript is `file.wpd.dsk`.
   `wp_print_reference.py print` does this for any number of files (about 3 s for the container plus
   the printing itself).

Measured on 2026-12-31: `passpost.prs` is the same file on every setup; `.wpc8x.set` differs from
run to run (485 of its 1,417 bytes between two setups), without effect on the output. `minimal_hello.wpd` printed after two
independent setups gave byte-identical PostScript (31,944 B).

### 1.4 What the PostScript holds
- `%!PS-Adobe-3.0`, `%%Creator: WordPerfect-6.1`, `%%Pages:` in the trailer.
- The page is set up in WPU: `bp` scales by 0.06 (1/1200 inch), and `0 <height> <width> co` gives the
  paper. `x y m` moves to a baseline, y counted from the bottom edge.
- Text: `/<face><n> findfont setfont/psz <s> def` with `psz` = the size in WPU (200 = 12 pt), then
  `(text)S`; `A`, `W` and `AW` are the spaced forms (`ashow`, `widthshow`, `awidthshow`); `U`..`u`,
  `DU`..`du` and `ST`..`st` bracket underline, double underline and strikeout.
- **Fonts are Type 3 bitmap fonts at 300 dpi**, one per face and size, built from WP's own
  rasterizer: `/<code> {w h true[0.25 0 0 -0.25 tx ty] {<hex rows>} imagemask}` followed by
  `Widths <code> [advance 0 llx lly urx ury]` in WPU. A pixel is 4 WPU; the first bitmap column
  is pixel column `-tx` counted from the origin of the glyph (the left bearing in pixels), and the
  baseline lies `ty` rows below the top of the bitmap. These bitmaps are the reference for the glyph rasterizer
  ([note 29](29-glyph-rasterizer.md)); `scripts/glyph_reference.py` collects them.
- The script reports `%%Pages` and every text run as x (from the left edge), y (baseline from the
  top edge) in WPU, face, size and text.

### 1.5 Use
- `scripts/compare_real_files.py printed` (also the last step of `oracle`) stores `printed_pages`
  in the cached `meta.json` of every file that has none; 0 means WP printed nothing.
- Still used for wordexact's own output: Ghostscript raster parity of wordexact's PostScript and
  PDF, and Poppler (`pdfinfo`, `pdffonts`, `pdftotext`) for structure. Those compare wordexact with
  itself.

---

### 1.6 Where WP puts things on paper (2027-01-01)
Measured in the PostScript of the 14 fixtures, 48 WP 6-8 files and 97 shipped files with
`scripts/compare_print.py`, and with documents made for each rule. 1 dot is 1/300 inch = 4 WPU. WP prints
its own faces as bitmaps at 300 dpi ("soft fonts") and uses the fonts of the printer for the printer's faces.
`layout/printed.rs` holds these rules; the window keeps its own (note 29).

- **Letters of soft fonts** advance by whole dots: `4 * round(round(width * size / 3000) / 4)`, halves up (9,803
  of 9,803 widths). Lines are still broken with the widths in WPU. A tab puts the pen back on its exact
  place; centered, right and decimal text is placed by its width on paper.
- **Too wide for the line**: with left justification the text runs over the margin (up to 120 WPU seen). With full
  (also in the last line of a paragraph), centered and right justification the first letters give one unit each (soft fonts 4 WPU, printer
  fonts 1), all letters the same number if one each is not enough, and the spaces take the rest.
- **Justified lines** with room `E` and `n` spaces after the last tab: less than one unit a space: the first
  `E / unit` spaces get one unit, the first also the remainder. Else every space gets `E / n` in whole
  units; a remainder below 8 WPU goes to the first space, a larger one in units to the first letters.
  Spaces grow by about 415 at most, then the letters are spread.
- **Dot leaders**: a dot and `n` spaces a step, on a grid from the left margin without the binding offset. Dot and
  space have the size of the text at the tab. The first dot stands at least a space after text
  and after a tab without dots; at the start of a line it needs none. The dots of two leaders in a row are one row without a gap
  (24 documents printed, 2027-01-02). Every dot needs room for itself and a space (widths in WPU) in front of the place where the
  text begins in the layout; only a leader that ends at the right margin with no text behind it needs no space
  there (2,100 leaders in soft fonts and 1,600 in printer fonts, 2027-01-02). In a printer font the dots are one
  text whose exact widths add up.
- **ASCII quotes**: `'` and `` ` `` are the curly ones of Adobe's StandardEncoding, as wide as these (333 in Times,
  not the 180 of `quotesingle`). The typographic apostrophe, character 4,28 (`’`), is printed with the
  straight `quotesingle`, 180 wide in Times (30 files of the corpus, no exception). wordexact prints them so; in a
  PDF the text keeps the characters of the document. 4,29 (`‘`) is not taken from Times but from WP's typographic
  symbols, and so are the apostrophes of set 1 (1,9 to 1,13; 1,9 is 340 wide). Found by printing all characters
  of sets 1, 4, 5, 6 and 8, each between two letters in Times. Not done: WP also takes `ł`, `ı`, `ﬁ`, `ﬂ`, the minus 6,0
  and the spacing accents 1,15 to 1,22 from Times.
- **Shadow**: the letter in its colour, a twentieth of the size lower and further right, and over it a white
  one with an outline in the colour.
- **Letters of no printer font** (Cyrillic and others) come from WP's symbol fonts and advance by whole dots, also
  between text in a printer font.
- **A space at the end of a justified line** needs no room: the line is not pushed together for it.
- **Underline**: the middle of the bar is 24 below the baseline, 12 thick; the second line of a double one at 48.
  **Strikeout**: a quarter of the size above the baseline, 10 thick. The same at every size. WP's filled bars
  end one dot before their right and lower side.
- **Reverse video** is printed (and shown) as plain text. **Redline**: three files print a `|` 240 right of the right
  margin beside redlined lines; where that is set in the file was not found, so wordexact does not draw it.
- **Printer fonts** (Times, Helvetica, Courier of the PostScript printer): laid out with the Adobe widths rounded to
  WPU, letters placed at the exact sums. A space is a ninth of the size, but the font's own space after text
  from a symbol font, until text in a soft font comes: 18,476 of 18,794 pieces agree, the others were not explained.
- **Baseline** of the first line of a page in a printer font: `em + 24 - (d + ceil((em - c - d) / 2) - 12)` with `c`
  and `d` from a cap height and a depth per face (Times and Times Bold 691/233, Italic 750/275, Bold Italic
  690/228, Helvetica 714/198, its bold 718/186, Courier 633/258 without the 24): all 216 measured ones. Soft
  fonts follow the same form with the pairs in `crates/wp-render/assets/metrics/print-faces.txt`; only the
  difference of the two numbers counts.
- **Em dash**: in the layout 754 thousandths of the size in every proportional face (window, 37 faces). On paper it is
  as wide as its bitmap, which has whole bytes: `l + 8 * ceil((r - l) / 8)` dots, `l` and `r` the edges of the dash
  at `floor(300 * size / 72)` dots per em. The edges differ by face (`print-marks.txt`): 691 of 741 advances in 39
  faces from 8 to 48 point come out exactly, the others nearly all one dot off (Ribbon 131: 14 of 19 off).
- **Raised and lowered text** stands a share of the size above its line that depends on the face: 390 thousandths in
  Roman-WP, 458 in Helve-WP, 380 in Courier-WP, 193 to 496 in the others (`print-marks.txt`), and 410, 450 and 365 in
  Times, Helvetica and Courier of the printer. Lowered text stands 0.543 of that below. Within 2 WPU at 19 sizes
  in 41 faces; before, 390 and 210 were used for all.
- **Text at an aligned tab** that would begin left of the paper: the window moves it to 348, the print does not, and it
  runs off the paper (48 of 48 lines with center, right and decimal tabs). wordexact does the same and warns.
- **Small capitals**: a space among them has 80% of the width, as the letters have, in the layout too. A line of
  nothing but small capitals is as high as any other (live, 36 point).
- **Styles of the printer's fonts** have their own baseline, also by attribute, and a line that mixes them is as high as
  their largest height and depth together: 226 instead of 224 for Times with its italic or Helvetica with its bold at 12
  point (three documents, every line of the first page). A descriptor that says bold (weight 0x90 or 0xA0) prints in the regular face
  (four descriptors, in documents of their own), but in the bold one if it has no name (`c4ad052906d7`, 23 headings); one that
  says italic prints italic.
- **Characters the printer's font lacks** (Cyrillic) have the widths of WP's symbol fonts, as in the other faces. WP prints them
  from its own fonts. wordexact has none that may be shipped, so it writes the Latin letter that looks the same (`А`, `р`) or
  draws the letter with strokes of its own (`wp-core/src/stroke_signs.rs`), in the window too, where a box stood before; in files
  it printed `?`. In a PDF such letters carry their character (`/ActualText`) and can be searched and copied. Their shapes are not WP's.
- **A row with only a graphics line** is one unit lower than the line is thick (thickness 1, 2, 3, 5, 12, 24, 60: 0, 1, 2, 4,
  11, 23, 59), plus the space set above and below.
- **Advance up or down at the end of a row**: what is left of the row has no height; the next row begins that much lower
  (`resume1`, `resume3`). Behind a place from the top edge (`brochur1`, `brochur2`) a row of full height follows.
- A **last page with nothing on it** is not printed. One with only a header or a footer is.
- Exports and printing of wordexact use the fonts and widths of a PostScript printer, as WP does here (the default
  since 2027-01-01). `--window-fonts` of `wp-cli export-ps` and `export-pdf` keeps the widths of the window.
  The Print dialog counts pages as they are printed.

Open (reviewer, 2027-01-01): 25% of WP's lines in the 48 WP 6-8 files and 21% in the shipped ones still have another baseline
here or other text. Nearly half of the lines without a partner are in the Russian file `2495467f5690`: its text is now nearly as long as
WP's (71 of 74 pages, 49 before). The next cause is page ends that fall one or two lines apart. (The header of
`d8226e38bd20` is corrected, see [note 39](39-editing-selections.md), section 13.)

## 2. Verified Binary Schemas & WP 8.1 Quirks

### New / Expanded `.wpd` Codes & Prefix Packets
- **Text Color (`0xD4 0x18`, `16 B`):** Non-deletable variable function storing `[R, G, B]` in `non_del[0..3]`. Added `RawVariableFunction::text_color(r, g, b)`, `Document::insert_text_color`, `LayoutState::text_color_rgb`, `PositionedGlyph::color_rgb` (omitted from serde JSON when black `[0, 0, 0]`), and RGB rendering in `wp-render`. Reveal Codes label: `[Color:#RRGGBB]`.
- **Paper Size / Orientation (`0xD1 0x11`, `340 B` WP 8.1 packet / `40 B` minimum):** Sets per-page `(width_wpu, height_wpu)` (e.g., Portrait `10200 x 13200` = `8.5" x 11.0"`, Landscape `13200 x 10200` = `11.0" x 8.5"`). Added `RawVariableFunction::paper_size`, `Document::insert_paper_size` (also updates `Document::page` when inserted before the first printable text token), and `LayoutState::apply_page_token`. Reveal Codes label: `[Paper:W"xH"]`.
- **Desired Font (`0x55`) Packet Builder:** Added `WpdPrefix::add_desired_font_packet(font_name)` with case-insensitive packet reuse, verified 24-byte metrics headers for `Roman-WP`, `Helve-WP`, and `Courier-WP`, UTF-16LE font name, and `"Type 1"` tail.
- **Font Face (`0xD4 0x1A`, `31 B`) vs Font Size (`0xD4 0x1B`, `31 B`):**
  - **Live WP 8.1 Quirk (`0xD4 0x1A` sets face ONLY):** Although `0xD4 0x1A` embeds a size word in `non_del[0..2]` (and `wordexact`'s layout parser reads `font_size_50pt()` from both `0x1A` and `0x1B` for corpus compatibility), live `xwp` ignores the size field inside `0xD4 0x1A` and leaves the toolbar and glyphs at `12 pt` unless `0xD4 0x1B` (`RawVariableFunction::font_size(sz)`) follows it.
  - **Fix:** `Document::insert_font_face(family, size_50pt)` emits `0xD4 0x1A` followed immediately by `0xD4 0x1B` whenever `size_50pt` is `Some(sz)`. Confirmed visually in live `xwp` (`18pt Helve-WP`, `14pt Helve-WP`, `12pt Roman-WP`, `10pt Courier-WP`).
  - Regenerating `tests/fixtures/phase5_m3_export_layout.wpd` increased its size from `4,189 B` to **`4,437 B`** (exact `+8 × 31 = +248 B` for the 8 explicit font-size changes), while `wordexact`'s Base-14/embedded PS/PDF SHA-256 digests remained bit-for-bit identical.
- **Canonical Diff Support (`wp-cli diff-wpd`):** Added volatile counts and canonicalizers in `crates/wp-cli/src/diff.rs` for `0xD4 0x18`, `0xD1 0x11`, and `0xD4 0x1A`/`0x1B` deletable tails.

### Empirical Live WP 8.1 & Font Asset Quirks
1. **Lazy background pagination on open:** Opening a multi-page `.wpd` in `xwp` displays `Page 1 of 1` in Header A until the user jumps past the end (`Ctrl+End`), which forces pagination across all 3 pages (`Page 1 of 3`).
2. **Header A focus & Shadow Cursor hazards:**
   - Clicking `(108, 205)` on `phase5_m3_export_layout.wpd` lands inside Header A's subdocument (`y = 203..218` at `1280x960`), causing `Ctrl+End` to stay inside Header A (`Page 1 of 1`) and `Alt+F3` to display Header A's Reveal Codes (`[Pg Num Disp] of [Tot Pgs Disp]`).
   - Clicking blank whitespace at `(350, 260)` triggers WP 8.1's Shadow Cursor, spuriously inserting three `[Hd Left Ind]` codes.
   - Clicking directly on body line 1 (`"WordExact"` at `(108, 248)`) avoids both issues cleanly; `Alt+F3` opens body Reveal Codes with zero `[Hd Left Ind]` artifacts and explicit `[Font: ...][Font Size: ...pt]` chips.
3. **Corel `Roman-WP` (`wpro____.afm` / `.pfb`) lacks `/Euro`:** Both live `xwp` and Ghostscript render a blank gap where `€` appears on Page 1, while `pdftotext` still extracts `€` (`U+20AC`) via `wordexact`'s PDF `/ToUnicode` CMap.
4. **Corel Type 1 `.pfb` binary quirks (verified across 548 local `.pfb` files):**
   - All 548 files use `(1, 2, 1, 3)` segments with `eexec` and `cleartomark`.
   - Six files (`futurmci.pfb`, `kabelbn.pfb`, `monalren.pfb`, and uppercase duplicates) carry 4 trailing padding bytes **after** the `0x80 0x03` EOF marker.
   - ASCII headers use CR (`\r`) line endings.
   - `parse_pfb_segments()` in `crates/wp-core/src/export.rs` stops at `0x80 0x03` (ignoring trailing padding) and normalizes `CRLF`/`CR` to `LF` with a single trailing `\n` on the ASCII header segment.

---

## 3. Pure-Rust DSC 3.0 PostScript & PDF 1.4 Architecture

All export logic lives strictly inside `crates/wp-core/src/export.rs` (zero GUI, FreeType, or OS dependencies; pure integer arithmetic where `1 WPU = 6 centipt` and `1/50 pt = 2 centipt`, `LF`-only, `BTreeMap` ordering, zero timestamps or random IDs).

### Public API & Re-exports (`wp_core`)
- `ExportError`, `EmbeddedType1Font`, `PfbSegments`, `FontEmbedProvider`
- `FontEmbedMode` (`Base14`, `EmbedType1`)
- `PageSubset` (`parse`, `select_indices` — supports ranges like `"2-3"` and optional `reverse_order`)
- `ExportMetadata` (`title`, `author`, `subject`, `creator`), `ExportOptions`
- `parse_pfb_segments`, `pfb_to_pfa` (64 uppercase hex chars/line), `extract_pfb_font_name`
- Backward-compatible `export_postscript*` / `export_pdf*` wrappers alongside `export_postscript_with_options` / `export_pdf_with_options`
- `wp-render`: `pfb_bytes_cache` + `impl FontEmbedProvider for FontCatalog`, and `PageRenderer::export_postscript_with_options` / `export_pdf_with_options`.

### Parity & Encoding Details
- **Full 27-slot CP1252 WinAnsi parity:** Added the remaining 11 CP1252 glyph names (`florin`, `circumflex`, `perthousand`, `Scaron`, `guilsinglleft`, `Zcaron`, `tilde`, `scaron`, `guilsinglright`, `zcaron`, `Ydieresis`) plus `oe`/`OE` in `crates/wp-core/src/afm.rs`, and wired all 27 CP1252 slots in `char_to_winansi` / `winansi_to_unicode`.
- **PostScript `ISOLatin1Encoding` alignment:** `/WE_MakeWinAnsi` overrides slots `39 /quotesingle`, `45 /hyphen`, and `96 /grave` plus all 27 CP1252 slots so PostScript matches PDF `WinAnsiEncoding` with **0 differing pixels** across Ghostscript 100 DPI and 300 DPI rasters.
- **Type 1 Embedding:**
  - PostScript: `%%DocumentSuppliedResources: font ...`, `%%DocumentNeededResources`, `%%BeginResource: font ...` (PFA-converted stream), `%%EndResource`.
  - PDF 1.4: `/FontDescriptor` (integer centidegree `ItalicAngle`, `/Flags` `32 | (fixed ? 1 : 0) | (italic ? 64 : 0)`, `/StemV` `80 | 120`), `/FontFile` (`/Length1`, `/Length2`, `/Length3`), and chunked `/ToUnicode` CMap (`<= 100` entries per `beginbfchar` block).
- **Geometry, Colors & Vector Parity:**
  - Arbitrary RGB via `fmt_rgb_unit` in both PostScript (`setrgbcolor`) and PDF (`rg`/`RG`).
  - Stretched-space underline continuity via expanded `advance_wpu` in `finalize_line_into()` (`crates/wp-core/src/layout.rs`).
  - `merge_horizontal_rects` (2 WPU tolerance) and unconditional closed-path `/TF` fills across all vector rectangles (underlines, double underlines, strikeouts, reverse-video boxes, table rules).
  - Per-page orientation & media size: DSC `%%Orientation`, `%%PageBoundingBox`, `%%PageOrientation`, `<< /PageSize [W H] >> setpagedevice`, and per-page PDF `/MediaBox [0 0 W H]`.
  - Deterministic PDF `/PageLabels` (tracking `PageLayout::page_number_method` captured at page start) and deterministic `/Info` dictionary (omitting `/CreationDate` and `/ModDate`).

### CLI & Motif GUI Integration
- **`wp-cli`:** Added `--embed-fonts`, `--pages`, `--reverse`, `--title`, and `--author` flags to `export-ps` and `export-pdf`, matching optional fields on JSON `Command::ExportPs`/`ExportPdf`, plus JSON commands `insert_paper_size`, `insert_text_color`, `insert_font_face`, and `insert_font_size`.
- **`wp-gui`:** Added `&File -> Print / Export...` (`Ctrl+P` / `Cmd+P`), `&File -> Export PDF...`, `&File -> Export PostScript...`, `&Format -> Page Size...`, toolbar `Print` button, and Motif dialogs (`show_print_export_dialog`, `show_page_size_dialog`, `save_pdf_file_dialog`, `save_ps_file_dialog`).

---

## 4. Verification Results

### Synthetic Fixture: `tests/fixtures/phase5_m3_export_layout.wpd` (`4,437 B`)
- **WPD SHA-256:** `22664ec1bd7d1224fd98fc66caff6c88b3dedd5fee9d31625f0b71a41ae13aed`
- **3 pages:** Portrait (`8.5" x 11.0"`) → Landscape (`11.0" x 8.5"`) → Portrait (`8.5" x 11.0"`), Header A (`Page X of Y`), Footer A, Bottom Right page numbering (suppressed on Page 1), `18pt`/`14pt Helve-WP`, `12pt Roman-WP`, `10pt Courier-WP`, full-justified continuous underline & double underline across stretched spaces, all key attributes, 4 RGB colors (`#003399`, `#006633`, `#990033`, `#000000`), verified WP extended WinAnsi chars (`' ` — – “ ” ‘ ’ € ™ © ® • … « » £ ¥ ¢ § ¶ é ß`), 3×2 merged table, 2-column landscape newspaper layout, and tabbed metric table. *(Note: `†`, `‡`, `œ`, `Œ` are not mapped by `unicode_to_wp_extended_char` in `codes.rs`, so those 4 remain unit-tested in `export.rs` directly.)*

| Font Configuration | `base14.ps` SHA-256 | `base14.pdf` SHA-256 | `embed.ps` SHA-256 | `embed.pdf` SHA-256 | `subset.pdf` (`2-3 --reverse`) | Embedded Fonts |
| --- | --- | --- | --- | --- | --- | --- |
| **Corel WP 8.1** (`reference/wp81`) | `b2222b48fb7b04a26607e15cd4571b5c9ebe9a5b44b40749f94fc6e044e661d7` | `87af4c741d040c7d3f541803d851e817703ef9050298d6b2ad804ad5e638176a` | `ac37c5cc13d509b22890ac5b8eaf39d6ec5fb740369c465c744b110da5913596` | `3f6a34ad65f8238d8b792c874dac25f5df036c63af6dee1e31a5a9cb1d947614` | `a0070f929566416570c400029c93695c9302520b757c2e160201ef4db2ece87d` | 5 (`Courier-WP`, `Helve-WP-Bold`, `Roman-WP`, `Roman-WP-Bold`, `Roman-WP-Italic`) |
| **Full X11 Type1** (`/usr/share/fonts/X11/Type1`) | `47b8a5aa1fa62803b6a29bdb83009279bf7c58d191ff58f54148791501fc46cd` | `9a3630cc1171f4ca6028f4ad622bc68b6c5526bf1b311195611d1beefa311b1c` | `efd4b24cb03bac9fa901fd053dcd26046ea33b334bcbb910a9f2876ee852f98c` | `6d4c7901efe6e7a0cd0e7e2c226c058d6b3afd2a302176015ec3ae868ae69d3e` | `cbf1593c885f77789846deab2f85340db29b3f859297aca4e65d131597d16ae5` | 4 (`CharterBT-{Bold,Italic,Roman}`, `Courier10PitchBT-Roman`) |
| **CI 2-file Charter** (`c0648bt_.{pfb,afm}`) | `e44fb19b627c538f4c79bc60ac38e1ef99fe9cd9a3c09be9efa511f429d66a0f` | `b313350d65942c3b17a81b7f975be5c3ff5e8b362c285350c774b05afc3c1d9a` | `9c832435d092999944cfd172fe5d5fe4ccd64e1c79da2853fd18b873548fb2b0` | `04f827e47644cbe26743acfcbd4799058453808531fd0972d4ee94c061ad825c` | `d498125a069ae49afde802e6fd9ae2ca35230bd31801b7228103097fe897ba86` | 1 (`CharterBT-Roman`) |

- **Artifact sizes (Corel):** `base14.ps` `27,674 B`, `base14.pdf` `41,338 B`, `embed.ps` `378,093 B`, `embed.pdf` `239,493 B`, `subset.pdf` `99,720 B`.
- **Ghostscript `10.02.1` PS ↔ PDF raster parity (ALL 3 font configs):**
  - `base14_100`: `diff_px = [0, 0, 0]`, sizes `[[850, 1100], [1100, 850], [850, 1100]]`
  - `base14_300`: `diff_px = [0, 0, 0]`, sizes `[[2550, 3300], [3300, 2550], [2550, 3300]]`
  - `embed_100`: `diff_px = [0, 0, 0]`, sizes `[[850, 1100], [1100, 850], [850, 1100]]`
  - `embed_300`: `diff_px = [0, 0, 0]`, sizes `[[2550, 3300], [3300, 2550], [2550, 3300]]`
- **Poppler `24.02.0` checks (ALL 3 font configs):**
  - `pdfinfo`: `embed.pdf` = `[[612.0, 792.0], [792.0, 612.0], [612.0, 792.0]]` pts; `subset.pdf` = `[[612.0, 792.0], [792.0, 612.0]]` pts (Page 3 then Page 2 reversed); `/Title` and `/Author` verified; no `/CreationDate`.
  - `pdffonts`: all embedded fonts report `emb = yes`, `uni = yes`.
  - `pdftotext`: `missing_text = []` (including `€` via `/ToUnicode`).

### Live WP 8.1 Oracle & Cross-Open (`scripts/diff_phase5_m3.py --cross-open-check`)
- **Cross-open (`tests/fixtures/phase5_m3_export_layout.wpd`) — PASS:**
  - `p1_live.png`: `Page 1 of 3`, `Pg 1 Ln 1.35" Pos 1"`, `18pt Helve-WP` bold title, `12pt Roman-WP`, `10pt Courier-WP`, full-justified underlined spans, attributes, 4 RGB colors, WinAnsi glyphs, and 3×2 merged table — zero error dialogs or attribute leaks.
  - `p1_reveal.png`: clean body Reveal Codes (`[Open Style: InitialStyle]`, `[Header A: Every Page, ...]`, `[Font: Roman-WP][Font Size: 12pt]`, `[Font: Courier-WP][Font Size: 10pt]`, zero `[Hd Left Ind]` artifacts).
  - `p2_live.png`: `Pg 2 Ln 1.35" Pos 1"`, toolbar `Helve-WP | 14`, `Page 2 of 3`, Landscape `11.0" x 8.5"` with 2-column newspaper layout and tabbed metric table.
  - `p3_live.png`: `Pg 3 Ln 1.35" Pos 1"`, toolbar `Helve-WP | 14`, `Page 3 of 3`, restored Portrait `8.5" x 11.0"` with persistent Header A / Footer A.
- **Ghostscript 100 DPI embedded PDF vs live `xwp` Page 1 (`f1_1px`):**
  - `phase2_gate.wpd`: **`0.9335`** (`prec = 0.9271`, `rec = 0.9400`, `10/10` bands matched, `dy = -0.07 .. +1.18 px`).
  - `phase5_multipage.wpd`: **`0.9905`** (`prec = 0.9864`, `rec = 0.9947`, `24/24` bands matched, `dy = -0.39 .. +0.93 px`).
  - `phase5_m3_export_layout.wpd`: **`0.7100`** (`prec = 0.6562`, `rec = 0.7735`, `11/11` bands matched; `dy = -0.02 px` on Header A, `+0.19 px` on `18pt Helve-WP`, `+3.97 px` on `10pt Courier-WP` band 3 propagating `+1.73..+2.99 px` to body lines 4–9 and `+1.11 px` on the table; additionally PDF renders `Reverse` as a solid black box with white text whereas `xwp`'s X11 screen driver displays uninverted black-on-white text).
  - `phase5_m2_tables_cols_styles.wpd`: `0.4183` — **pre-existing M2 layout delta (not modified here):** band measurement confirms `Heading 1` (`dy = +1.18 px`) and `Inline important` (`dy = -0.02 px`) align, while the table top sits `19 px` (`1` line height) higher in `wordexact` than live `xwp` because `xwp` adds an extra blank line spacer between `CalloutPara` and `[Tbl Def]`.

### Corpus Stress Test & Regressions
- **49-file filtered corpus (`wp60` 6 + `wp61_81_bare` 43) with `target/release/wp-cli --embed-fonts`:**
  - `49/49` exported to both `.ps` and `.pdf`, `pdfinfo_ok = 49/49`, **`total_pages = 1310`**, **`failures = 0`**.
  - Earlier in the same M3 export engine, `11/11` diverse multi-page documents (`67` pages total) verified at **`0` diff px** in Ghostscript 100 DPI PS↔PDF comparison (`050194.wp` 4p, `145272.wp` 5p, `216361.wp` 8p, `658431.wp` 8p, `485739.wp` 8p, `TOPOPREC.WPD` 7p, `233401.wp` 7p, `664903.wp` 6p, `503941.wp` 5p, `521383.wp` 5p, `552268.wp` 4p).
- **Workspace & regressions:**
  - `cargo test --workspace`: **61/61 passed, 0 warnings** (`wp-cli` 7, `wp-core` 31 + 7 `wpd_roundtrip`, `wp-gui` 9, `wp-render` 7).
  - `diff_phase4_replay.py --wp-cli-only`: `6/6` PASS.
  - `diff_phase5_multipage.py --wp-cli-only`: PASS.
  - `diff_phase5_m2.py --wp-cli-only`: PASS.
  - `test_phase3_gui_xvfb.py`: `diff_pixels = 0`, ALL PASSED.
  - `test_wpd_corpus.py`: `wp60` `6/6`, `wp61_81_bare` `43/43`, `0` fail, `0` panic.
- **Cross-platform CI (`.github/workflows/ci.yml`):** Verified green on GitHub Actions run [`52642469316`](https://github.com/skgsara/wordexact/actions/runs/52642469316) (`a9524be`): **52/52 `[MATCH]`**, `0` `[MISMATCH]` bit-for-bit across `ubuntu-latest` and `windows-latest` (5 Phase 3 + 29 Phase 4 + 6 Phase 5 M1 + 6 Phase 5 M2 + 6 Phase 5 M3 digests).
