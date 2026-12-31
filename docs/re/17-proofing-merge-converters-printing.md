# 17 — Proofing, Mail Merge, Converters, Native Printing & Full PerfectScript (Phase 9 Milestone 4)

## Overview
Phase 9 Milestone 4 completes WordPerfect 8.1 feature parity across `wp-core`, `wp-render`, `wp-cli`, and `wp-gui` using **100% clean-room dictionaries, lexicons, fixtures, and codecs** while maintaining:
- **Zero GUI/OS rendering dependencies** in `crates/wp-core` (and zero new external crates added to workspace `Cargo.toml`).
- **Zero floating-point arithmetic** (`f32`/`f64`) in `crates/wp-render/src/`.
- **Bit-exact cross-platform parity expanded `76 → 82`** (`ALL 82/82 [MATCH]`, FreeType `2.13.2`), with **0 diffs across all 76 pre-M4 digests** vs M3 CI baseline run [`52765625235`](https://github.com/skgsara/wordexact/actions/runs/52765625235).

> **Note on Live Reference Binary:** `reference/wp81` was not populated in this cloud VM environment. Binary compatibility and real-world legacy parsing were validated against the pinned public-domain `corpus-v1` corpus (`335` total files, including `286` real legacy WP 4.2/5.0/5.1/Mac files).

---

## 1. Proofing, QuickCorrect & Thesaurus (`crates/wp-core/src/proofing.rs`)
- **Spell-As-You-Go & Spell Checker (`SpellDictionary`):**
  - Built-in English word list: 134,565 words from SCOWL 2020.12.07 (sizes 10-70, American, British, Canadian and Australian spellings, acceptable variants) plus about 160 further terms: product and computing words, and correct words that look like a slip in a more common one (`vaccinees`, `luminaires`). It is stored front coded with a frequency tier and case forms in `crates/wp-core/assets/spell/en_words.bin` (687 KB) and searched in place by `crates/wp-core/src/lexicon.rs`; nothing is expanded on the heap. Permissive licence in `assets/spell/LICENSE.scowl`; format, provenance and pinned source hash in `scripts/build_spell_lexicon.py` (`--check` verifies the committed file). Nothing comes from Corel's `.lex` files.
  - The list holds all regular inflections, so built-in words are matched exactly (plus possessives, hyphenated compounds and a few free prefixes such as `non-`). The loose suffix rules (`-s`, `-ed`, `-ing`, ...) apply only to words loaded from plain word lists, Hunspell `.dic`/`.aff` files or the user dictionary; applied to the full list they would accept `occured` and `writting`. Names must be capitalized.
  - The word scanner reads WP's typographic apostrophe (`4,28`) and hard hyphen (`0x84`) as part of a word and skips soft hyphens (`0x82`, `0x86`, `0x90`), so `don’t` is one word.
  - Suggestions (at most two edits) are ranked by typing-error likelihood, then word frequency; `ofthe` offers `of the`. Duplicate-word and irregular-capitalization checks; plurals of acronyms (`PCs`) are correct.
  - `spell-check --auto-fix` applies only known typing errors, swapped neighbouring letters (`ie`/`ei`, or any in words of nine letters or more, but not in the ending `-aire`) and wrongly doubled consonants, when no other word is as close. Doubled vowels and swaps in shorter words are left to the user: they changed correct words (`dischargees`, `saidst`). It never changes capitalized words (except `THe`), words with digits, codes or accents, parts of paths and addresses, terms used three times or more, words next to another unknown word, doubled words, or text that does not look like English.
  - Corpus check (23 WP 5.x-8.x documents, 301,106 words): 32,857 issues with the former 5,347-word list, 5,131 now, mostly names, abbreviations and chemical or medical terms. Over 275 documents (2,180,541 words) `--auto-fix` changes 36 words.
  - Pure-integer wavy red squiggle in `crates/wp-render/src/renderer.rs` (`draw_spell_squiggles()`, RGBA `[220, 20, 20, 255]`, `px.rem_euclid(4)` → `0, 1, 2, 1`, `base_y = gy + 2`) drawn strictly for body `&page.lines`.
  - `RenderConfig::default().show_spell_as_you_go` and `Preferences::default().proofing.spell_as_you_go` both default to **`false`** to keep all 76 pre-M4 CI digests byte-identical.
  - `PageRenderer` tracks `spell_dict_rev: u64` and `RenderedView::last_spell_dict_rev: u64` so dictionary edits invalidate cached frames deterministically.
- **QuickCorrect (`QuickCorrectEngine`):**
  - Typo, symbol, sentence-start capitalization, two-leading-caps, smart-quote, and double-space rules with both as-you-type boundary triggering (`wp-gui`) and batch execution (`QuickCorrectApply` / `QuickCorrectRun`).
  - The word list holds no abbreviations: entries also apply to words in capitals. Typed into live WP 8.1, `nw si ehr nad ot fo yr cna` stay as they are in lower case, capitals and with an initial capital, while `teh`, `adn`, `TEH` and `ADN` are corrected.
  - No capital after an abbreviation. Live WP 8.1 leaves the next word alone after single letters (`v.`, `J.`), letters with stops between them (`e.g.`, `p.m.`, `U.S.`), `...` and `vs. etc. approx. Dr. St. no. Inc. Co. jr. sr. dept. jan. feb. ave. est. corp. max. min. ext. ft. hrs. gov. rev.`, but writes `Mr. De Gaulle`, `vol. Ii`, `fig. Four`, `Ltd. Entities`. wordexact leaves the word alone in those cases as well (deliberate difference).
  - Disabled by default inside `wp-cli json` sessions so automated replay scripts observe exact raw keystrokes unless explicitly enabled.
  - Fixed `apply_on_boundary` to also capitalize dictionary typo / two-caps replacements at sentence start (when the lowercased word contains ASCII letters), corrected `"unempoyed"` → `"unemployed"`.
- **Thesaurus (`Thesaurus`):**
  - Clean-room synonym/antonym clusters with custom `.ths` loader and a recursive drill-down Motif dialog (with `Back` navigation history) in `wp-gui`.

---

## 2. Mail Merge, Envelopes, Labels & Multi-Key Sort (`crates/wp-core/src/merge.rs`)
- **Collision-Free `0xDB 0x90..=0x9B` Merge Codes (`codes.rs`):**
  - Dedicated `RawVariableFunction` builders/accessors (`merge_field`, `merge_end_field`, `merge_end_record`, `merge_date`, `merge_if`, `merge_else`, `merge_endif`, `merge_if_blank`, `merge_if_not_blank`, `merge_field_names_code`, `merge_next_record`, `merge_comment`), formatted in Reveal Codes as `[MRG:FIELD(Name)]`, `[ENDFIELD]`, `[MRG:DATE]`, `[MRG:IF(...)]`, `[MRG:ELSE]`, `[MRG:ENDIF]`, etc.
  - Canonicalized cleanly in `wp-cli diff-wpd` via `VolatileCounts::db_90_9b_canonicalized`.
- **Mail Merge Engine:**
  - Accepts `.wpd` data files (`FIELDNAMES` / `ENDFIELD` / `ENDRECORD`), first table grids, and delimited text (CSV/TSV/custom delimiter).
  - Supports conditional `IF`/`IFBLANK`/`IFNOTBLANK`/`ELSE`/`ENDIF`, `NEXTRECORD`, `DATE` (with deterministic `--fixed-date` override), and `remove_blank_lines_from_empty_fields`.
- **Envelopes, Labels & Sort:**
  - Envelopes (`Com10`, `Com9`, `Monarch`, `Dl`) with auto-detected mailing address (`detect_mailing_address`) and pure-integer **USPS POSTNET** barcode encoded as a WPG 2.0 graphics box.
  - Avery label presets (`Avery5160`, `Avery5161`, `Avery5162`, `Avery5163`, `Avery5164`, `Avery5167`).
  - Multi-Key Sort across `Line`, `Paragraph`, `MergeRecord`, and `TableRow` records (alphanumeric/numeric, ascending/descending, optional case sensitivity), undoable inside `wp-gui`.

---

## 3. File Format Converters & Encryption (`crates/wp-core/src/convert.rs`)
- **OLE2 / CFBF Compound Documents:** Reader supporting CFBF v3 (`512 B` sectors) and v4 (`4096 B` sectors) extracting `PerfectOffice_MAIN`, plus a deterministic v3 writer (`D0 CF 11 E0 A1 B1 1A E1`).
- **Legacy WordPerfect Importers:** Clean-room WP 4.2 (`0xCB`/`0xCE`/`0xD0`/`0xD8`/`0xC0` leading markers and paired attribute bytes), WP 5.0, and WP 5.1 (`\xffWPC` header, product `1`, type `10`) importers.
- **Bidirectional Converters:** RTF 1.5, HTML5 (fixed `is_table_off()` closing tag handling in `export_rtf` and `export_html`), and Plain Text (UTF-8, UTF-16LE/BE with BOM, CP1252).
- **WordPerfect XOR Encryption:** Supports `WP42_ENCRYPTED_MAGIC` (`[0xFE, 0xFF, 0x61, 0x61]`) and standard XOR-encrypted `.wpd` (`wp_xor_crypt` starting at offset `16`), returning `ConvertError::PasswordRequired` / `WrongPasswordOrUnsupportedEncryption` on missing/wrong passwords.
- **Strict Prefix Invariant:** `WpdPrefix::parse()` continues to reject raw OLE2 and raw encrypted headers so `prefix_rejects_ole_and_encrypted_files` and `test_wpd_corpus.py` retain exact WP 6–8 prefix validation.

---

## 4. Native OS Printing (`crates/wp-core/src/print.rs`)
- Cross-platform spooler integration with deterministic `PrintCommandPlan`:
  - **Linux & macOS:** CUPS `lp` (with `lpr` fallback) and `lpstat` printer enumeration.
  - **Windows:** Win32 / PowerShell raw spooling.
- Supports `copies`, `collate`, `duplex` (`Simplex`/`LongEdge`/`ShortEdge`), `PrintPayloadFormat::{PostScript, Pdf}`, `--dry-run`, and `--spool-file`.

---

## 5. Full PerfectScript Macro Coverage, `wp-cli` & `wp-gui`
- **`crates/wp-core/src/macro_engine.rs`:** Expanded `MacroHost` / `HeadlessMacroHost`, built-in functions (`StrLeft`, `StrRight`, `Trim`/`StrTrim`, `StrReplace`, `Min`, `Max`, `Mod`, `DateString`, `TimeString`, `SpellCheckWord`, `ThesaurusFirst`), system variables (`?Version` → `"8.1"`, `?SelectionActive`, `?WordCount`, `?DocSize`, `?CurrentWord`, `?Page`, `?Line`, `?Pos`, `?InTable`, `?TableCell`, `?TableRow`, `?TableColumn`, `?TableColumns`, `?TableRows`, `?Bold`, `?Italics`, `?Underline`, `?FootnoteCount`, `?EndnoteCount`, `?BookmarkCount`, `?GraphicsBoxCount`), and M1–M4 commands (`TableCreate` updated to place cursor inside cell `A1`, `WPChar`, `TabSet`, `FootnoteCreate`, `BookmarkCreate`, `HyperlinkCreate`, `OutlineDefine`/`OutlineItem`, `CounterDefine`/`CounterIncrement`, `EquationCreate`, `FloatingCellCreate`, `QuickCorrectAdd`/`QuickCorrectRun`, `MergeField`, `SpellAsYouGo`/`SpellAddWord`, `Sort`, etc.).
- **`crates/wp-cli`:** Added 6 subcommands (`spell-check`, `thesaurus`, `mail-merge`, `sort`, `convert`, `print`), `--spell-as-you-go` on `render`, `--fixed-date` on `play-macro`, 22 M4 JSON session commands, and `db_90_9b_canonicalized` in `diff.rs`.
- **`crates/wp-gui`:** Added `--spell-as-you-go` flag (with post-`--prefs` override), `wp_core::import_document` for CLI inputs, `OpenDoc` password-retry loop, `NativePrinter` arm in Print/Export dialog, `Proofing` tab inside `show_pref_display_dialog()`, 8 new Motif modal dialogs (Spell Checker, QuickCorrect, Thesaurus, Mail Merge, Envelope, Labels, Sort, Password), reusable detached `MenuButton` dynamic spell context menu on flagged words (preserving the static `doc_ctx_menu` otherwise), and menu items strictly inside the existing **8 top-level menus** (`&File/Save Password-&Protected...`, `&Format/&Envelope...`, `&Format/&Labels...`, `&Tools/&Spell Check...`, `&Tools/Spell-As-You-&Go`, `&Tools/&Thesaurus...`, `&Tools/&QuickCorrect...`, `&Tools/&Merge...`, `&Tools/So&rt...`).

---

## 6. Legacy Corpus Conversion Results (`reference/corpus/filtered/`)
Ran `python3 scripts/diff_phase9_m4.py --corpus-legacy --wp-cli target/debug/wp-cli` across all **286** legacy files:

| Bucket | Total | Converted & Re-Parsed | Panics | Notes |
| --- | ---: | ---: | ---: | --- |
| `wp50` | 10 | **10** (100%) | 0 | All converted & re-parsed cleanly via `wp-cli inspect` |
| `wp51` | 272 | **272** (100%) | 0 | All converted & re-parsed cleanly via `wp-cli inspect` |
| `wp42_and_mac` | 4 | **2** (50%) | 0 | Non-converted: `812d181f1bef_WP3.wpd` (Mac WP v2.2, `UnsupportedLegacyFormat`) & `5209024eff85_WP4.wp` (leading bytes `0xCB 0x0A 0x01 0xF6`) |
| **Total Legacy** | **286** | **284** (99.3%) | **0** | Combined with `49/49` WP 6.0–8.1 = **333/335 (99.4%)**, `0` panics |

Standard `python3 scripts/test_wpd_corpus.py`: `wp60` **6/6**, `wp61_81_bare` **43/43**, `wp42_and_mac` 4/4 rejected, `wp50` 10/10 rejected, `wp51` 272/272 rejected, **0 panics across all 335 files**.

---

## 7. Verification Metrics & New CI Digests
- **Clean-room fixtures:**
  - `tests/fixtures/phase9_m4_form.wpd` (`1,108` B, SHA-256 `47d5adffac5f2b5e9cd6c97dc24b350441d6b67bdc0e2a68f96dd22dc6ff8087`)
  - `tests/fixtures/phase9_m4_data.wpd` (`1,395` B, SHA-256 `dcbcc43eb5eacd86adf564ac29a107bfefa438bfc35e667757cc1503fd1bc331`)
  - `tests/macros/03_phase9_full_coverage.wcm` (`2,343` B, SHA-256 `dbbb9453a54f5deecbaaddc1c2cf8f009509199be2787df12c709b31a720ba9d`, uncompiled, zero `0x0A`/`0x13`/`0x15` packets)
- **Phase 9 M4 CI Parity Digests (`--fixed-date 2026-01-15`, 2-file Charter font):**
  - `merged_wpd_sha256`: `d9f88da780514ce9c615b7244ca90f9b32779975b3bd807fe15487037d5438a4`
  - `spell_png_sha256`: `aad51433f1606095f4039978ea241062c24a6cd0663511b5094008d9288fa737` (`73` red squiggle px `[220, 20, 20, 255]`)
  - `envelope_pdf_sha256`: `cecb91b287373b90f123e00429d9e079f5e6dae9b493699da8d35fb764e7d7ab` (Ghostscript PS↔PDF diff px: **`[0]`**)
  - `rtf_roundtrip_wpd_sha256`: `1a43f5acabfe8a291202c72df5056491887115260eface738cf593976bca857e`
  - `html_roundtrip_wpd_sha256`: `6b3fe1bb844e690d046723516399dd6eda852d4b3c9e81e66b10209a23dec260`
  - `macro_m4_wpd_sha256`: `23b8b52c0d150c47c77a7323093838b19f0175704a968d20ac6a173c323af202`
- **Tests:** `cargo test --workspace` & `cargo test --release --workspace` — **120/120 passed**, **0 warnings** (`wp-core` 67/67 + 7/7 `wpd_roundtrip`, `wp-render` 15/15, `wp-gui` 19/19, `wp-cli` 12/12).
- **Zero-float check:** `rg '\bf32\b|\bf64\b' crates/wp-render/src/` → **0 matches**.
- **Linux `no-pango` `wp-gui`:** `5.8 MiB`, `FT_SYMBOLS=0`, `25` shared libs, zero Pango/Cairo/HarfBuzz/GLib/Pixman (`target/release/wp-gui`: `5.8 MiB`, `target/release/wp-cli`: `6.0 MiB`).
- **Offline diff suites:** **9/9** passing (`diff_phase5_m3`: `[0, 0, 0]` GS at 100 & 300 DPI Base-14 & embedded; `diff_phase9_m3`: unchanged, `[0, 0, 0]` GS; `diff_phase9_m4`: **20/20 `[OK]`**, `gs_ps_pdf_diff_px=[0]`).
- **Local determinism parity:** **`ALL 82/82 [MATCH] BIT-FOR-BIT (FreeType 2.13.2) ACROSS run-debug, run-release!`** (incl. `no_pango_gui_smoke`), with **`checked=76, diffs=0`** against M3 CI baseline run [`52765625235`](https://github.com/skgsara/wordexact/actions/runs/52765625235).
- **`Xvfb` GUI suites:** **7/7** passing (`test_phase3_gui_xvfb.py`, `test_phase6_gui_xvfb.py` QuickMenu `diff=22995 px`, `test_phase7_mdi_xvfb.py`, `diff_phase9_{m1,m2,m3,m4}.py --gui-xvfb` w/ `gui_drawn=True`, `squiggle_px=73`, `exit_rc=0`), with visual inspection confirming crisp red squiggles and POSTNET envelope barcode rendering.
- **Live Cross-Platform CI:** Verified green on GitHub Actions run [`52778553250`](https://github.com/skgsara/wordexact/actions/runs/52778553250) (`fc23cd3`): **7/7** live runners green (`linux-x86_64`, `linux-aarch64`, `linux-i686`, `linux-armv7`, `windows-x86_64`, `windows-i686`, `windows-aarch64`) with **`ALL 82/82 [MATCH] BIT-FOR-BIT (FreeType 2.13.2)`** (macOS CI remains opt-in via `include_macos=true`).

### Cross-Platform CI Notes
- **Windows 64-bit MSVC Debug Stack Overflow (run `52776916836` → fixed in `fc23cd3` / run [`52778553250`](https://github.com/skgsara/wordexact/actions/runs/52778553250)):** On the initial push (`7ef66ad`), all 5 Linux/`windows-i686` runners passed and matched **`ALL 82/82 [MATCH] BIT-FOR-BIT`**, while `windows-x86_64` and `windows-aarch64` exited `rc=3221225725` (`stack overflow`) inside `wp-cli json` before processing any command. `objdump` showed `clap` derive's `<Subcommands as Subcommand>::augment_subcommands` allocating `992 KiB` on the stack in debug builds (plus `244 KiB` in `wp_cli::main`), exceeding Windows' default `1 MiB` main-thread stack. Fixed in `crates/wp-cli/src/main.rs` (`fc23cd3`) by running `run_main()` on a worker thread with an explicit `8 MiB` stack (reducing `wp_cli::main`'s frame to `0x198` = 408 B), and verified green across all 7 platforms on run [`52778553250`](https://github.com/skgsara/wordexact/actions/runs/52778553250).
