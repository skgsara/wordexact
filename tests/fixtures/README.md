# Synthetic Test Fixtures (`tests/fixtures/`)

Only small, clean-room synthetic `.wpd` fixtures belong in this directory.
`.gitignore` ignores `*.wpd` everywhere else in the repository while whitelisting `/tests/fixtures/*.wpd` and `/tests/fixtures/**/*.wpd`.

## Included Fixtures
- `minimal_hello.wpd` (804 B) — Minimal WP 8.1-compatible document with basic text and Open Style header.
- `margins_and_attrs.wpd` (905 B) — Exercises margins, paired formatting attributes, and extended/international characters.
- `phase2_gate.wpd` (1,430 B) — 1-page Phase 2 visual/layout gate document covering margins, Large/Bold/Italic title, multi-line word-wrap, non-breaking `[HSpc]`, tabs, Underline/Double Underline/Strikeout/Small Caps, and extended characters.

## Real-World Test Corpus
For broader real-world WP `<= 8.1` testing without bloating Git history, fetch the pinned public-domain [`corpus-v1` release](https://github.com/skgsara/wordexact/releases/tag/corpus-v1) (335 unique files) into gitignored `reference/corpus/`:

```bash
python3 scripts/fetch_wpd_corpus.py --from-release
cargo build -p wp-cli
python3 scripts/test_wpd_corpus.py
```
