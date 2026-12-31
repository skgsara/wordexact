# Status and handoff (2026-12-31)

Where the project stands against its goal, what is still wrong, and how to go on. The plan itself is
[ROADMAP.md](../ROADMAP.md); figures from before this work are in [the audit](AUDIT-2026-12-30.md).

**The goal is not met, and no build should be released.** The work from here is Phases 10-15.

## State by goal

| Goal | State | Evidence |
|---|---|---|
| Real files survive | Good | 148/148 WP 6-8 files are byte-identical after an unedited save |
| WP accepts our files | Good on the fixtures | 14/14 fixtures open, edit and save in live WP 8.1 without a hang or lost text |
| Same text as WP | Nearly | 281/285 old files (WP 4.2/5.x), 49/49 WP 6-8 files, 99/99 shipped templates |
| Same page counts | Partly | 258/283 old, 46/49 WP 6-8, 90/99 shipped (96 when Corel's fonts are visible) |
| Same line ends | Partly | 91.0% of 133,383 old, 96.4% of 20,307 WP 6-8, 266 of 406 shipped |
| Pixel-exact canvas | Not met | Letters are still drawn with FreeType. WP's own rasterizer is described in [note 29](re/29-glyph-rasterizer.md) but not implemented |
| PDF parity | Partly | WP 8.1 for Linux has no PDF export; its PostScript is the reference. Page counts are compared, page contents only in samples |
| All features | Not met | Phase 14: 87 menu commands missing and 26 shallow at the audit; few were added since |
| Speed and memory | Partly | Opening, typing in bursts, deleting and searching are about as fast as WP or faster. Page Down, going to the end after an edit, and some saves are slower. Memory is 2.5 to 3.5 times WP's. See [note 28](re/28-performance.md) |
| 7 Linux and Windows targets | Good | Tests pass on all 7, and 82/82 digests of their output are equal ([run 53023383556](https://github.com/skgsara/wordexact/actions/runs/53023383556), `8a03904`). This compares wordexact with itself, not with WP |
| macOS | Waiting | GitHub's hosted runners; opt-in in CI |

"Same" figures are for a build as users get it: the free fonts in the repository, the measured widths
of WP's six printer faces, and none of Corel's files.

## Independent checks

Two separate checks on 2026-12-31 tried to break the merged work. Both found that the gates of Phases
10, 11 and 12 were **not met**. Most defects were then repaired, and the repairs were tested by the one who
made them. **Nobody else has rechecked them**, so start there.

Proven by these checks: atomic saves (60 kills during a save, every file valid), no typed text lost
(15 fast typing runs), the lossless round trip, the comparison tool, and incremental layout equal to
a full one (1056 checks).

## Known defects

Data and compatibility:
- Rare unpaired attributes after long random edits (about 10 in 4700 runs); also open from those runs:
  counts of pasted text, deleted date codes and hidden parameters.
- Return typed next to the end code of a paragraph style moves that code on saving.
- 4 of 285 old files (WP 4.2/5.x) differ from WP in their text.
- About 29 merge commands only warn.
- Some large TIFF files are taken for WP 4.2 documents and imported as meaningless text.

Layout:
- Text beside a box uses one side only; WP fills every room from the left (16 of 88 files with boxes).
- A table beside a paragraph box is drawn over the box; WP moves the first row's text down.
- Center tabs with text beyond the right margin, the grid of dot leaders, some indents with few tab stops.
- A binding offset in the middle of a page should apply to the whole page.
- Footnotes of parallel columns carried to an empty page stand 13 pt too low.
- Imported equations are 5 to 15% too high.

Speed and memory (0.10 CPU, 24 MiB):
- Slower than WP: a held Down arrow, Page Up and Page Down, scroll arrows, Ctrl+End after an edit at 40 and 200 pages, saving at 200 pages and, in 2 of 3 trials, saving a document with tables and notes. Ctrl+End after an edit may have become slower with the last changes.
- Cut or Paste of a whole 200-page document needs 52 or 76 MiB.

## Next steps

1. Recheck the repairs (commits `429abd3` to `7cbcba6`) independently, against live WP.
2. Close the gates of Phases 10 and 11. Tick an item only with proof.
3. Phase 13: write the rasterizer from [note 29](re/29-glyph-rasterizer.md). It is the largest single step towards an exact canvas.
4. Phase 12: the slow steps above.
5. Phase 14, then 15.

## Decisions for the owner

- Is "486/Pentium-class" an emulated limit or real hardware? Real hardware needs an `i586` build without SSE2.
- Is the 24 MiB limit the container's count or the resident memory of the process? The first holds for everything but Cut and Paste of 200 pages; the second does not hold.
- How much slower than WP may a step be before the Phase 12 gate fails? Runs at 0.10 CPU differ by about 100 ms.
- WP leaves boxes with OLE objects empty; wordexact draws their pictures. Keep that?
- Some files of `corpus-v1` are IMO circulars, not public domain as labelled. Postponed by the owner; to be settled before a release.

Settled: widths measured from WP's output may be included; widths from Corel's or Bitstream's metrics files may not.

## How to check

A fresh machine has no reference files. Set them up first ([reference/NOTES.md](../reference/NOTES.md)):

```bash
./scripts/setup_reference.sh
python3 scripts/fetch_wpd_corpus.py --from-release
cargo build --workspace && cargo build --workspace --release
```

| Check | Command | Needs |
|---|---|---|
| Unit and integration tests | `cargo test --workspace` | nothing |
| Offline suites | `python3 scripts/diff_phase*.py --wp-cli-only` (one at a time; needs the debug build) | nothing |
| Unedited save | `python3 scripts/test_lossless_roundtrip.py` | corpus |
| Comparison with WP | `python3 scripts/compare_real_files.py oracle`, then `compare` | corpus, Docker, WP |
| Window | `scripts/test_{phase3_gui,phase6_gui,phase7_mdi,safe_saving}_xvfb.py` | Xvfb |
| Speed | `python3 scripts/bench_vs_xwp.py --trials 3 --cpu 0.10 --mem 24 --gate` | Docker, WP, `no-pango` build |
| Random edits | tests `paged_layout`, `paint_fuzz` with the settings in [note 28](re/28-performance.md) | nothing |

The `oracle` step takes hours; its results are kept in `reference/`, which is not in git. To see
what users get, run `compare` with `WORDEXACT_METRICS=/nonexistent` and without Corel's fonts visible.
`WP 8.1` prints and its window sometimes count pages differently; the comparison accepts either.
