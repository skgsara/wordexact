# Synthetic Test Fixtures (`tests/fixtures/`)

Only small, clean-room synthetic `.wpd` fixtures belong in this directory.
`.gitignore` ignores `*.wpd` everywhere else in the repository while whitelisting `/tests/fixtures/*.wpd` and `/tests/fixtures/**/*.wpd`.

## Included Fixtures
- `minimal_hello.wpd` (804 B) — Minimal WP 8.1-compatible document with basic text and Open Style header.
- `margins_and_attrs.wpd` (905 B) — Exercises margins, paired formatting attributes, and extended/international characters.
- `phase2_gate.wpd` (1,430 B) — 1-page Phase 2 visual/layout gate document covering margins, Large/Bold/Italic title, multi-line word-wrap, non-breaking `[HSpc]`, tabs, Underline/Double Underline/Strikeout/Small Caps, and extended characters.
- `phase5_multipage.wpd` (1,448 B) — 3-page Phase 5 Milestone 1 fixture covering Header A (`Page X of Y`, discontinued on Page 3), Footer A, Bottom Right page numbers, and Page 1 suppression.
- `phase5_m2_tables_cols_styles.wpd` (2,997 B) — 2-page Phase 5 Milestone 2 fixture covering `Heading 1`, `EmphChar`, `CalloutPara`, a 3×3 merged table with wrapped/bold cells, Newspaper/Balanced/Parallel columns, and a 6×3 split table (`S1C1..S6C3`).
- `phase5_m3_export_layout.wpd` (4,437 B) — 3-page Phase 5 Milestone 3 fixture covering Portrait→Landscape→Portrait transitions (`0xD1 0x11`), explicit `0xD4 0x1A`/`0x1B` font face+size switches (`18pt`/`14pt Helve-WP`, `12pt Roman-WP`, `10pt Courier-WP`), Header A/Footer A/Bottom Right page numbers, full-justified continuous underline & double underline across stretched spaces, RGB text colors (`0xD4 0x18`), verified WP extended WinAnsi chars, a 3×2 merged table, 2-column landscape newspaper layout, and tabbed metric table.
- `phase9_m1_typography.wpd` (2,106 B) — 3-page Phase 9 Milestone 1 fixture covering Header A, Delay Codes (`0xD1 0x15` + `0x08` delaying a `1650`-WPU left margin to Page 2), same-line `CenterOnMargins` + `FlushRight`, custom Tab Set (`Left`, `Center`, `Right+Dot`, `Decimal+Dot` with `12.50` / `1234.50`), Left/Hanging/Double indents & Back Tab, hyphenation (`0xD3 0x06`, H-Zone `10%`/`4%`, soft/cancel hyphen), Advance (`Down 240`, `Right 300`), verified WP Character Sets 3/4/6/8 (`┌──┐│└─┘`, `—`, `∑≤∞`, `απΩ`), Center Current Page, Widow/Orphan, Conditional EOP, Block Protect, and hard page breaks for Draft/Two-Page View verification.
- `phase9_m2_longdoc.wpd` (5,662 B) — 7-page Phase 9 Milestone 2 fixture covering Footnotes & Endnotes (`0xD7`/`0xDA`) + Endnote Placement (`0xD3 0x14/15`), Watermark A (`25%` shading, suppressed on Page 2 via `0x40`), Comment (`0xD4 0x1D` → `0x1B` → `0x08`), Bookmark & QuickMark (`0xD4 0x25` → `0x09`), external + internal Hyperlinks (`0xD4 0x34..=0x37`), Legal Outline, Bullets & `Figure` Counter (`0xDC 0x50..=0x55`), generated TOC / Index (`2-4`) / TOA (`2-7`) / Cross-References in the native codes of [26](../../docs/re/26-native-refs.md), and Master link to `phase9_m2_subdoc.wpd`.
- `legacy_reference_codes.wpd` (3814 B) — the former `phase9_m2_longdoc.wpd` with the private codes `0xDB 0x40..=0x72` of older wordexact versions, to test their conversion.
- `phase9_m2_subdoc.wpd` (1,123 B) — Companion subdocument fixture linked by `phase9_m2_longdoc.wpd` to verify Master/Subdocument expand (with PID remapping & cycle guard) and condense round-tripping.
- `phase9_m3_graphics_tables_eq.wpd` (16,702 B) — 3-page Phase 9 Milestone 3 fixture covering left-aligned PNG raster box (`SquareRight` wrap, double border, caption), right-aligned WPG 2.0 `VectorScene` (`SquareLeft` wrap, `WEV1` metadata, arrow/rounded rect/ellipse, caption), shaded `TextBox`, inline Euler equation + display Quadratic & Matrix equations, Quarterly Sales WPG 2.0 bar chart, EPS vector badge, 4×23 `Table1` splitting across Pages 2–3 with repeating header row, double/dashed borders, alternating row shading, numeric spreadsheet formulas (`*`, `SUM`, `AVE`, `IF`, `PMT`, percent), and two inline Floating Cells (`TotalAmt`, `TaxAmt`).
- `phase9_m4_form.wpd` (1,108 B) — Phase 9 Milestone 4 clean-room Mail Merge form fixture using collision-free `0xDB 0x90..=0x9B` merge codes (`DATE`, `Salutation`, `Name`, `Company`, `Address1`, `Address2`, `CityStateZip`, `IF(Tier=Gold)...ELSE...ENDIF`, `IFNOTBLANK(Note)...ENDIF`, `Balance`).
- `phase9_m4_data.wpd` (1,395 B) — Companion 3-record Mail Merge data fixture (`Gold` w/ `Address2`+`Note`, `Standard` w/ blank `Address2` & `Note` verifying blank-line removal, and `Gold` w/ UTF-8 `"José Rivera"`).


## Real-World Test Corpus
For broader real-world WP `<= 8.1` testing without bloating Git history, fetch the pinned public-domain [`corpus-v1` release](https://github.com/skgsara/wordexact/releases/tag/corpus-v1) (335 unique files) into gitignored `reference/corpus/`:

```bash
python3 scripts/fetch_wpd_corpus.py --from-release
cargo build -p wp-cli
python3 scripts/test_wpd_corpus.py
```
