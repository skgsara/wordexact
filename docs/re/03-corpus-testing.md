# Real-World WordPerfect (`<= 8.1`) Corpus Collection & Stress-Test Results

Clean-room documentation of the reproducible local corpus pipeline (`scripts/fetch_wpd_corpus.py` and `scripts/test_wpd_corpus.py`).
All downloaded third-party files live strictly inside the gitignored `reference/corpus/` directory. **Zero external `.wpd` / `.wp` / `.iso` files are committed to Git.**

## 1. Corpus Sources & Acquisition

Run locally (stdlib Python 3 + `curl` + `7z`):

```bash
python3 scripts/fetch_wpd_corpus.py --govdocs-shards 100 --with-archive-isos --with-web-pages
cargo build -p wp-cli
python3 scripts/test_wpd_corpus.py
```

Sources probed / collected in this run:
- **GitHub open-source corpora (19/19 fetched):**
  - `LibreOffice/core` (`writerperfect/qa/unit/data/writer/libwpd/pass/*`): `WP1.wpd`, `WP3.wpd`, `WP4.wp`, `WP5.wp`, `WP6.wpd`, plus 5 CVE/EDB regression inputs.
  - `openpreserve/format-corpus` (`office/wordprocessing/WordPerfect*/*`): includes `TOPOPREC.WPD` (1.1 MB CC0 document also hosted in `ross-spencer/opf-format-corpus`), `testWordPerfect_6_61.wpd`, `testWordPerfect_51_52.doc`, `testWordPerfect_50.doc`, `testWordPerfect_42.doc`.
  - `apache/tika` (`tika-parser-miscoffice-module/.../test-documents/testWordPerfect*`): WP 4.2, 5.0, 5.1, and 6.x fixtures.
- **SourceForge `libwpd` OSS-Fuzz seed corpus (280 files):** `wpdfuzzer_seed_corpus.zip` (~3.4 MB, fetched with `curl -A "curl/8.5.0"`).
- **DigitalCorpora `govdocs1` (U.S. `.gov` public-domain corpus, shards `000..=099`):** 42 WP documents extracted directly via HTTP `Range` requests against ZIP central directories (without downloading full 300 MB shard archives).
- **Public `.gov` / `.edu` web probe:**
  - `https://www.moeb.uscourts.gov/chapter-15-local-forms` yielded 7 live U.S. Bankruptcy Court `.wpd` forms (all empirically identified as WP X9 from 2020 via `0x5E` and properly filtered out).
  - `https://faui.uchicago.edu/` had 0 direct `.wpd` hrefs on the landing page.
- **Internet Archive Legal Forms CD-ROMs (`--with-archive-isos`):**
  - `top-50_202603` (`TOP50.iso`): InstallShield-packed installer (`_SETUP.1`), 0 loose `.wpd` files.
  - `301-legal-forms` (`301 Legal Forms.iso`): 299 `.doc` files verified to be Microsoft Word OLE2 (`WordDocument`), 0 `.wpd` files.
- **Local WP 8.1 reference tree (8 files):** `license.wpd` and the 7 WP documents in `usr/lib/wp8/samples/` (excluding `draft.wpg`).

## 2. Empirical `0x5E` Prefix TimeStamp Version Calibration (`<= 8.1` Filter)

Before filtering, all 75 WP 6.1+ files carrying Packet Type `0x5E` (12-byte Prefix TimeStamp) were inspected across the collected corpus (including the 7 `moeb.uscourts.gov` forms):

```text
Offset   Size  Field          Observed Values
0..4     4     dos_date_time  u32 LE (low u16 = DOS time, high u16 = DOS date)
4..8     4     wp_build       u32 LE (e.g., 225..484 for WP 8, 528..883 for WP 9)
8..10    2     wp_minor       u16 LE (0 in all 75 observed packets)
10..12   2     wp_major       u16 LE (8=WP8, 9=WP9, 10=WP10, ..., 13=X3, 14=X4, 16=X6, 19=X9)
```

Observed distribution across all 99 `wp61+` / OLE / encrypted candidates:

| `(wp_major, wp_minor)` | Count | DOS Date Range | Build Numbers | Decision |
| --- | ---: | --- | --- | --- |
| `NO_0x5E` (WP 6.1 / 7.0 / 8.1 Linux) | 24 | — | — | **KEEP** |
| `(8, 0)` (WP 8) | 26 | 1998-07-06 .. 2014-09-30 | `0, 225, 268, 393, 478, 484` | **KEEP** |
| `(9, 0)` (WP 9 / 2000) | 24 | 1999-11-09 .. 2006-06-01 | `528, 588, 664, 738, 883` | REJECT |
| `(10, 0)` (WP 10 / 2002) | 7 | 2004-03-17 .. 2015-07-22 | `518, 663, 671, 719` | REJECT |
| `(11, 0)` (WP 11) | 3 | 2003-11-07 .. 2005-11-04 | `233, 300` | REJECT |
| `(12, 0)` (WP 12) | 4 | 2004-08-05 .. 2008-04-29 | `238, 288, 499` | REJECT |
| `(13, 0)` (WP X3) | 2 | 2006-11-29 .. 2007-10-10 | `406, 470` | REJECT |
| `(14, 0)` (WP X4) | 1 | 2011-12-07 | `755` | REJECT |
| `(16, 0)` (WP X6) | 1 | 2015-08-26 | `388` | REJECT |
| `(19, 0)` (WP X9, `moeb.uscourts.gov`) | 7 | 2020-10-15 .. 2020-12-02 | `325` | REJECT |

> **Notable finding:** `LibreOffice/core`'s `WP6.wpd` actually carries `0x5E` `(9, 0)` (saved by WordPerfect 9) and was properly filtered out under the strict `<= 8.1` rule.

### Deduplicated Corpus Breakdown (SHA-256, without `--with-web-pages` re-run)

| Bucket | Count | Status |
| --- | ---: | --- |
| `wp60` | 13 | Kept (Phase 1 round-trip target) |
| `wp61_81_bare` | 48 | Kept (Phase 1 round-trip target) |
| `wp7_8_ole` | 1 | Kept (OLE2 wrapper; non-panic reject check) |
| `wp50` | 9 | Kept (non-panic reject check) |
| `wp51` | 159 | Kept (non-panic reject check) |
| `wp42_and_mac` | 44 | Kept (non-panic reject check) |
| `encrypted` | 1 | Kept (non-panic reject check) |
| **Total Kept (`<= 8.1`)** | **275** | |
| `rejected_wp9_plus` | 42 | Filtered out (49 including the 7 `moeb.uscourts.gov` WP X9 files) |
| `rejected_non_wp` | 6 | Filtered out (5 malformed CVE/EDB non-WPC files + 1 `file_type=58`) |

## 3. `wp-cli` Differential Stress-Test Results

Running `python3 scripts/test_wpd_corpus.py` across all **275** kept WP `<= 8.1` documents:

| Bucket | Total | Pass | Byte-Exact | Clean Reject | Fail (Real) | Fail (Fuzz) | Panic |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `wp60` | 13 | **13** | 2 | 0 | 0 | 0 | 0 |
| `wp61_81_bare` | 48 | **48** | 5 | 0 | 0 | 0 | 0 |
| `wp7_8_ole` | 1 | 0 | 0 | **1** | 0 | 0 | 0 |
| `wp50` | 9 | 0 | 0 | **9** | 0 | 0 | 0 |
| `wp51` | 159 | 0 | 0 | **159** | 0 | 0 | 0 |
| `wp42_and_mac` | 44 | 0 | 0 | **44** | 0 | 0 | 0 |
| `encrypted` | 1 | 0 | 0 | **1** | 0 | 0 | 0 |

- **100% (61/61)** of real-world WP 6.0–8.1 bare `.wpd` documents (including 1.1 MB `TOPOPREC.WPD`, 411 KB / 149,345-token `govdocs1/000115.wp`, and 905-packet `125041.wp`) round-tripped with `reparsed_tokens_match: true` and `reparsed_text_match: true`.
- **100% (214/214)** of unsupported legacy/OLE/encrypted files exited cleanly with typed `WpdError` and zero panics.

### Notable Real-World Quirks Observed
1. **`WP6_wp_line_count.wpd` (27-byte header gap):** Only 1 of the 61 files had `doc_area_ptr > packets_end` (`745` vs `718`). Those 27 bytes are a `0xDD0A`/`0xDD0B` Open Style pair placed before `doc_area_ptr` — matching the buggy SDK generic-header offset example (`718 + 27 = 745`).
2. **`661637.wp` (9-byte deletable payload on `0xE0 0x11`):** Contains 3 soft left tabs with 9-byte deletable bodies (`00 00 00 dc 05 2e 00 2e 00 01 dc 05`, caching dot-leader `.` and target WPU). Stripping those deletable bytes down to the canonical 10-byte `0xE0 0x11` form opened cleanly in live WP 8.1.

No `wp-core` code changes were required; 0 real-world WP 6.0–8.1 bare failures occurred.

## 4. Live WP 8.1 (`Xvfb`) Verification of External Round-Tripped Files

Six diverse external round-tripped `.wpd` files were opened via `./scripts/run_wp81_xvfb.sh --display 81 --wait 6 --screenshot ...` and visually inspected — **all 6 rendered cleanly with zero error or corruption dialogs**:

| File | Source | Size | Verified Visually |
| --- | --- | ---: | --- |
| `TOPOPREC.WPD` | OPF / `openpreserve` (CC0) | 1,099,409 B | Dutch thesis chapter, CG Times 18pt bold, headings, bullets, italics |
| `testWordPerfect_6_61.wpd` | `openpreserve` | 4,048 B | Dutch pangram, Courier-WP 12pt bold heading + body paragraph |
| `000115.wp` | `govdocs1:000` (US `.gov`) | 411,294 B | Cyrillic Russian text, `Heading 1 (Auto)`, CG Times 18pt bold (149,345 tokens) |
| `044846.wp` | `govdocs1:044` / `libwpd` | 249,875 B | IMO circular letterhead with vector emblem, multi-column table, Helve-WP |
| `WP6_tableBorders.wpd` | `libwpd` seed corpus | 5,388 B | Single-border, borderless, and double-border tables |
| `661637.wp` | `libwpd` seed corpus | 14,775 B | EPA Office of Water notice, Courier 10cpi, 0.75" margins (`Pos 0.75"`) |

## 5. Pinned Public-Domain Release (`corpus-v1`)

To avoid committing third-party binaries to Git history or breaking CI due to upstream link rot, the verified public-domain / permissively licensed subset is published as a non-latest GitHub Release ([`corpus-v1`](https://github.com/skgsara/wordexact/releases/tag/corpus-v1)) on `skgsara/wordexact`.

Publishing is automated via [`.github/workflows/publish-corpus.yml`](../../.github/workflows/publish-corpus.yml) (manual `workflow_dispatch` using GitHub's native `GITHUB_TOKEN`, verified in run [`52577888018`](https://github.com/skgsara/wordexact/actions/runs/52577888018) with bit-for-bit pinned SHA-256 verification on `ubuntu-latest`).

- **Fast-path fetch (pinned SHA-256 verified end-to-end against live `corpus-v1`):**

```bash
python3 scripts/fetch_wpd_corpus.py --from-release
cargo build -p wp-cli
python3 scripts/test_wpd_corpus.py
```

- **Rebuild / stage locally from upstream:**

```bash
python3 scripts/fetch_wpd_corpus.py --govdocs-shards 1000 --clean-only --package-release reference/corpus/release_staging
```

### Release Composition & Provenance

- **Archive:** `wpd-corpus-v1.tar.gz`
  - **Compressed size:** 8,639,261 bytes (8.24 MiB)
  - **Uncompressed size:** 34,812,692 bytes (33.20 MiB)
  - **SHA-256:** `4f2b7db70595d516d4681dbb22bf865dc76f5a37dd0adb3eba02ecb44672e45d`
  - **Accompanying assets:** `manifest.json`, `PROVENANCE.md`, `SHA256SUMS`
- **Included sources (335 unique SHA-256 files; 378 candidates scanned across all 1,000 `govdocs1` shards with 0 failed shards, 359 unique SHA-256 total, 21 rejected WP 9+, 3 rejected non-WP/unsupported):**
  - DigitalCorpora `govdocs1` (`000..999`, U.S. `.gov` public domain, 17 U.S.C. § 105): 326 unique kept files (364 extracted)
  - `openpreserve/format-corpus` (CC0): 5 files
  - `LibreOffice/core` (`writerperfect/qa/unit/data/writer/libwpd/pass/`, MPL-2.0): 4 files
  - `apache/tika` (Apache-2.0): 3 files
  - *(3 files overlap across sources after SHA-256 deduplication: `testWordPerfect_42.doc` in OPF & Tika, `testWordPerfect_5_0.wp` in Tika & `govdocs1:126`, and `testWordPerfect_5_1.wp` in Tika & `govdocs1:758`.)*
- **Explicitly excluded from `corpus-v1`:** `wp81_local` (Corel proprietary files), `libwpd_fuzz` (unverified SourceForge seed archive), and `libreoffice_cve` (malformed exploit regression inputs).
- **Filtered WP 9+ / unsupported exclusions from the 1,000-shard clean scan:** 21 WP 9+ (`9`: 13, `10`: 2, `11`: 2, `12`: 2, `13`: 2) and 3 non-WP/unsupported (`039629.wp` and `253121.wp` `file_type=58`, `946494.wp` `unsupported_version_2.3`). Within kept `wp61_81_bare` (43 files), 17 carry `0x5E` `wp_major=8` and 26 have no `0x5E` packet.

### `corpus-v1` Stress-Test Results (`wp-cli` on 335 Clean Files)

| Bucket | Total | Pass | Byte-Exact | Clean Reject | Fail (Real) | Fail (Fuzz) | Panic |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `wp60` | 6 | **6** | 0 | 0 | 0 | 0 | 0 |
| `wp61_81_bare` | 43 | **43** | 0 | 0 | 0 | 0 | 0 |
| `wp51` | 272 | 0 | 0 | **272** | 0 | 0 | 0 |
| `wp50` | 10 | 0 | 0 | **10** | 0 | 0 | 0 |
| `wp42_and_mac` | 4 | 0 | 0 | **4** | 0 | 0 | 0 |
| **Total** | **335** | **49** | 0 | **286** | **0** | **0** | **0** |

- **100% (49/49)** of WP 6.0–8.1 bare documents passed round-trip (`reparsed_tokens_match: true`, `reparsed_text_match: true`).
- **100% (286/286)** of legacy WP 4.2/Mac/5.0/5.1 documents exited cleanly with zero panics.

## 6. Files with another copyright

Searching the text of all 335 files of `corpus-v1` found five circulars of the International Maritime
Organization (IMO). They came with `govdocs1`, which collected files from `.gov` sites, but they are
no works of the US government and not in the public domain. **Copyright: International Maritime Organization**
(`COMSAR/Circ.15` holds a joint manual of IMO, IHO and WMO). The files themselves have no copyright line.
This project has no licence for them; they serve only to test reading and are not in Git.

| File | Source | Circular | SHA-256 begins |
|---|---|---|---|
| `318893.wp` | `govdocs1:318` | MSC/Circ.816, MEPC/Circ.331 (25 June 1997) | `0458d2895108` |
| `044846.wp` | `govdocs1:044` | COMSAR/Circ.15 (9 March 1998) | `0a24993c7583` |
| `318904.wp` | `govdocs1:318` | COMSAR/Circ.16 (4 March 1998) | `44de2ab144ad` |
| `321055.wp` | `govdocs1:321` | MSC/Circ.803 (9 June 1997) | `ddf13b4022bc` |
| `466804.wp` | `govdocs1:466` | MSC/Circ.772, MEPC/Circ.319 (19 December 1996) | `e9392ea61d15` |

The search looked for the names of IMO only. Other files of `govdocs1` may have authors outside the
US government too; that was not checked.
