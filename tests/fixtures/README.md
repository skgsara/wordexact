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

## Real-World Test Corpus
For broader real-world WP `<= 8.1` testing without bloating Git history, fetch the pinned public-domain [`corpus-v1` release](https://github.com/skgsara/wordexact/releases/tag/corpus-v1) (335 unique files) into gitignored `reference/corpus/`:

```bash
python3 scripts/fetch_wpd_corpus.py --from-release
cargo build -p wp-cli
python3 scripts/test_wpd_corpus.py
```
