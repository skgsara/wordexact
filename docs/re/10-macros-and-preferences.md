# Phase 5 Milestone 4 — PerfectScript Macro Engine, Preferences & Document Summary (`0x12`)

Clean-room specification, reverse-engineered WordPerfect 8.1 quirks, architecture, and differential verification results for **Phase 5 Milestone 4**: PerfectScript `.wcm` decoding/encoding/execution/recording, 10-category Preferences hub & deterministic `LF`-only INI persistence, Find/Replace, Convert Case, Go To, interactive Font chooser, Extended Document Summary (`0x12`), and cross-platform CI parity.

---

## 1. Empirical Live WordPerfect 8.1 Findings

### `.wcm` Macro Containers & In-Place Auto-Compilation
- **Format:** `.wcm` files are standard WP 6/7/8 `.wpd` containers (`file_type = 10`, version `2.1`, `index_area_ptr = 0x0200`) carrying PerfectScript source text in the document area.
- **Uncompiled interop:** When `xwp -macro /work/<name>.wcm` opens a `.wcm` file that omits compiled bytecode/metadata packets (`0x0A`, `0x13`, `0x15`; `packet_count = 4`), live WP 8.1 compiles the source **in place** (adding those 3 packets, bringing `packet_count` to `7`) and immediately executes it.
  - `tests/macros/01_formatting_and_layout.wcm`: `1,374 B` (`4` packets, uncompiled) → `2,758 B` (`7` packets, compiled by `xwp`).
  - `wordexact`-recorded `recorded.wcm`: `1,012 B` (`4` packets, uncompiled) → `1,638 B` (`7` packets, compiled by `xwp`).
- **`WpdPrefix::strip_compiled_macro_packets()`** zeroes `0x0A`/`0x13`/`0x15` slots so edited `.wcm` files saved by `wordexact` are guaranteed to recompile cleanly in live WP 8.1 without proprietary bytecode.

### Live-Verified PerfectScript Grammar & Quirk Notes
1. **`AttributeAppearanceToggle` uses plural `Italics!` (not `Italic!`):**
   - Running `AttributeAppearanceToggle ({Attrib: Italic!})` in live `xwp -macro` fails compilation with:
     `'ITALIC' is not defined as a value set member.`
   - Confirmed against `reference/wp81/usr/lib/wp8/wplib/wpmcce.hlp` and `xwp` binary strings (`attributeOn(BOLD)`, `attributeOn(ITALICS)`, `attributeOn(UNDERLINE)`): valid members are `Bold!`, **`Italics!`**, `Underline!`, `DoubleUnderline!`, `Strikeout!`, `Redline!`, `SmallCaps!`, `Outline!`, `Shadow!`, `Every!`.
   - `Interpreter::parse_attr_enum` accepts both `"italic"` and `"italics"`, while `MacroRecorder::to_source()` emits `Italics!` for live WP 8.1 compatibility.
2. **Relative Size & Position macro commands (`wpmcce.hlp`):**
   - Relative size attributes use `AttributeRelativeSizeToggle (Size: <ExtraLarge!|VeryLarge!|Large!|Small!|Fine!|NormalSize!>)` (and `AttributeRelativeSize`).
   - Vertical position attributes use `AttributePositionToggle (Position: <Superscript!|Subscript!|NormalPosition!>)` (and `AttributePosition`).
   - `MacroRecorder` and `Interpreter::exec_command` both implement these exact commands and enum members.
3. **`Tab ()` on a centered line (`[Just:Center]`):**
   - Across all three live cross-play macros (`01_formatting_and_layout.wcm`, `recorded.wcm`, `recorded_probe.wcm`), executing `Tab ()` right after `Justification (Justification: Center!)` caused live `xwp` to emit **`[Hd Left Ind]`** (`0xE0 0x30`, `flags = 0x40`) instead of **`[Tab]`** (`0xE0 0x11`).
   - `wordexact` intentionally keeps `Tab ()` mapped to `[Tab]` so `play_macro` matches direct `insert_tab` editing (`0` diffs in `diff-wpd --fail-on-diff`), while documenting this live `xwp` divergence.
4. **Shipped reference macros (`transpos.wcm`, `capital.wcm`):**
   - Both start with a leading space before `//` comments (` ///***`), handled cleanly by the lexer.
   - `transpos.wcm` runs `SelectCharPrevious()` → `Character:=?SelectedText` → `DeleteCharPrevious()` → `PosCharPrevious()` → `Type(Character)` → `PosCharNext()` (no extra `PosCharPrevious()` before `SelectCharPrevious()`), transforming `"ab"` → `"ba"`.
   - `capital.wcm` computes `RC:=ToUpper(?RightChar)` before entering `While(((RC<"A") Or (RC>"Z")) And (?RightCode<>0))` (omitting `ToUpper` inside the loop body); `wordexact` runs it on `"hello"` and produces `"Hello"`.
   - Both `reference/wp81/usr/lib/wp8/wpmacros/transpos.wcm` and `capital.wcm` execute cleanly via `wp-cli play-macro` without touching any compiled bytecode packets.
5. **Reference `.wprc/wp8x.set` vs clean-room INI:**
   - WP 8.1 stores user settings in binary `.wprc/wp8x.set` created in the working directory, organized under a 10-icon Preferences hub (`Display`, `Environment`, `Files`, `Summary`, `Font`, `Convert`, `Application Bar`, `Keyboard`, `Colors`, `Print`).
   - Rather than replicating an undocumented binary `.set` blob, `wordexact` models all 10 categories cleanly in `crates/wp-core/src/prefs.rs` with a deterministic `LF`-only INI codec (and never auto-loads `~/.wprc/wordexact.ini` on startup so default renders stay bit-identical).

### Extended Document Summary (`0x12`) Binary Schema
Packet type `0x12` (`flags = 0x08`, `use_count >= 1`) stores a sequence of `(u16 rec_len, u16 tag, u16 rtype, u16 reserved, payload)` records:

| Tag | `rtype` | Field | Payload Encoding |
| --- | --- | --- | --- |
| `0x0011` | `0x0001` | Descriptive Name | **Fixed `520 B` slot** (`8 B` header + `512 B` NUL-terminated UTF-16LE) |
| `0x0012` | `0x0001` | Descriptive Type | NUL-terminated UTF-16LE |
| `0x000E` | `0x0004` | Creation Date | `[year_le:2, month, day, hour, min, sec, 0x00, 0x00, 0xFF]` (or `0x00 0x00` when absent) |
| `0x0027` | `0x000C` | Revision Date | Same `SummaryDate` encoding as `0x000E` |
| `0x0005` | `0x0001` | Author | NUL-terminated UTF-16LE |
| `0x0030` | `0x0001` | Typist | NUL-terminated UTF-16LE |
| `0x002E` | `0x0001` | Subject | NUL-terminated UTF-16LE |
| `0x0002` | `0x0001` | Account | NUL-terminated UTF-16LE |
| `0x001A` | `0x0001` | Keywords | NUL-terminated UTF-16LE |
| `0x0001` | `0x0002` | Abstract | NUL-terminated UTF-16LE |

Empirically verified both ways:
- Decoding live WP 8.1's `reference/phase5_m4_probes/live_sum/with_summary.wpd` extracts `descriptive_name = "TestName"`, `descriptive_type = "TestType"`, `creation_date = 2026-12-30 00:39:49`, and WP 8.1's default Author/Typist strings (note: typing into WP 8.1's Motif Author box without clearing its default path leaves `"/usr/TestAuthorlib/wp8/wplib/.wp8styles"`).
- Cross-opening `wordexact`'s `summary.wpd` in live WP 8.1 (`File -> Properties -> Document Summary...`) displays every field cleanly (`Phase 5 M4 Gate`, `Test Report`, `12/30/2026`, `WordExact Author`, `WordExact Typist`, plus WP 8.1's own live Revision Date timestamp on open).

---

## 2. Clean-Room Architecture

- **`crates/wp-core` (zero new dependencies — only `serde` and `thiserror`; zero GUI/OS/clock deps):**
  - `wpd/prefix.rs` & `wpd/mod.rs`: `SummaryDate`, `DocumentSummary`, `WpdPrefix::document_summary()`, `set_document_summary()`, `strip_compiled_macro_packets()`.
  - `prefs.rs`: 10-category `Preferences`, `MeasureUnit`, `DefaultViewPref`, `DefaultZoomPref`, `SizeAttributeRatios`, `RedlineMethod`, `SaveWorkspacePref`, `KeyboardProfile`, `ColorScheme` (`WpGrey`, `WpBlue`, `ClassicPaper`), and deterministic `LF`-only INI codec.
  - `document.rs`: `document_summary`, `set_document_summary`, `insert_justification`, `insert_line_spacing`, `FindOptions`, `CaseMode`, `find_text` (1:1 Unicode lowercase folding on `needle_chars`), `replace_range_with_text`, `replace_all`, `convert_case_range`.
  - `layout.rs`: configurable `size_ratios: SizeAttributeRatios` in `LayoutOptions` and `LayoutState` (default ratios match empirical WP 8.1 values: `60/80/120/150/200/60`).
  - `macro_engine.rs`: `.wcm` codec (`decode_wcm_source`, `encode_wcm_bytes`), lexer/parser, deterministic `Interpreter` (bounded by `DEFAULT_MAX_MACRO_STEPS = 100_000` and `MAX_MACRO_CALL_DEPTH = 64`), `MacroHost` / `HeadlessMacroHost`, and `MacroRecorder`. Explicit `host.set_selection_anchor(None)` on `DeleteActiveSelection`, `SelectOff`, `SelectMode`, `EditCut`, and `ReplaceCurrent` ensures `?BlockActive` clears properly.
- **`crates/wp-render`:**
  - Extended `RenderConfig` with 10 preference fields preserving exact defaults (including `zoom_percent == 100` fast path), added `RenderConfig::apply_preferences()`, `PageRenderer::layout_document_with_options()`, black `chip_ink` for Reveal Codes chip labels, `reveal_show_spaces_as_diamonds` toggle, and `reveal_wrap_lines` support.
- **`crates/wp-cli`:**
  - Added CLI subcommands `play-macro`, `inspect-macro`, and `encode-macro`.
  - Added 12 JSON session commands (`record_macro_start`, `record_macro_pause`, `record_macro_stop`, `play_macro`, `find_replace`, `convert_case`, `set_document_summary`, `get_document_summary`, `set_preferences`, `get_preferences`, `save_preferences`, `load_preferences`), `SessionMacroHost`, `MacroRecorder` hooks across mutators, and `size_ratios` propagation into layout and PS/PDF export.
- **`crates/wp-gui`:**
  - `state.rs`: `Preferences`, `MacroRecorder`, `GuiMacroHost`, find/replace/case/goto/font/justification/line-spacing/summary/macro/prefs methods, `blinking_cursor` guard, `REC` / `REC (Paused)` status mode, `status_bar_units` readout, and `size_ratios` export forwarding.
  - `dialogs.rs`: interactive `show_font_dialog` (replacing `show_font_info_dialog`), `show_find_replace_dialog`, `show_go_to_dialog`, `show_line_spacing_dialog`, `show_document_summary_dialog`, `show_macro_record_dialog`, `show_macro_play_dialog`, `show_macro_editor_dialog`, and `show_preferences_hub_dialog` (10 icons + 10 category sub-dialogs, including `Display` tabs for `Document` / `View/Zoom` / `Reveal Codes`).
  - `canvas.rs` & `main.rs`: 11 `UiAction` variants, `KeyboardProfile`-aware shortcuts (`Ctrl+F10`, `Shift+Ctrl+F10`/`Alt+F10`, `Ctrl+F2`/`Ctrl+F`, `Ctrl+G`, `Shift+Ctrl+F3`/`Alt+F3`, `F9`, `Wp60Dos` `F2`), `--prefs` and `--macro` CLI flags, `Tools/Macro/Pause` sync, and full menu wiring under `File`, `Edit`, `Format`, and `Tools`.

---

## 3. Verification Results

### Clean-Room Macro Fixtures (`tests/macros/`)
- `01_formatting_and_layout.wcm`: `1,374 B`, `20` statements, uncompiled (`has_compiled_bytecode = false`), SHA-256 `c9f3546859bfd3600f4f4185706c07801d325d53f47314448066321399365a8b`.
- `02_variables_loops_and_editing.wcm`: `1,399 B`, `24` statements, uncompiled (`has_compiled_bytecode = false`), SHA-256 `6e1d3bb4be010bce9c1688bfb57354ee2a761f0ef3a24542a55ed6560e1a8f19`.

### Offline Deterministic SHA-256 Digests (`scripts/diff_phase5_m4.py --wp-cli-only`)
All 11/11 offline checks pass (`macro_01_deterministic`, `macro_01_text_and_pages`, `macro_02_deterministic`, `macro_02_text_and_codes`, `recorded_wcm_inspect`, `recorded_replay_diff_clean`, `prefs_ini_lf_only`, `prefs_ini_roundtrip_eq`, `prefs_render_changed`, `find_replace_and_case`, `document_summary_roundtrip`):

| Font Configuration | `m1_wpd_sha256` | `m1_png_sha256` | `m2_wpd_sha256` | `recorded_wcm_sha256` | `prefs_png_sha256` | `summary_wpd_sha256` |
| --- | --- | --- | --- | --- | --- | --- |
| **CI 2-file Charter** (`c0648bt_.{pfb,afm}`) | `39c3d9b7a08094d46f7044e28c8e26b98a550f10cb204788e006b629a2e0b84b` | `290c627e432c8ab3e6be7b93ebee1de334a54b3b3f879771ffc465d814d2c8a9` | `58e5e2f776abbc032ab1657bafc257bb7c4af2ec5be3c0fb7323d3e67c53a5bf` | `a17d9fb6ac8c52b5eca79b6f183f868ff4558121647b7ebac2b3ad33237e3ea0` | `2234ae2ab6b44bfc044728fffcde97e394743aeb23a49354cbd746bd1c788263` | `6e2292dc2ea11e6749939cf78ff02f0452aa2b8c64395b6c4175a95d14ad7297` |
| **Full X11 Type1** (`/usr/share/fonts/X11/Type1`) | `39c3d9b7a08094d46f7044e28c8e26b98a550f10cb204788e006b629a2e0b84b` | `6c0683e03467b4b1c9d14d89f78a16801fad1db9843f29eecdee73e7b1a90833` | `58e5e2f776abbc032ab1657bafc257bb7c4af2ec5be3c0fb7323d3e67c53a5bf` | `a17d9fb6ac8c52b5eca79b6f183f868ff4558121647b7ebac2b3ad33237e3ea0` | `2234ae2ab6b44bfc044728fffcde97e394743aeb23a49354cbd746bd1c788263` | `6e2292dc2ea11e6749939cf78ff02f0452aa2b8c64395b6c4175a95d14ad7297` |
| **Corel WP 8.1** (`reference/wp81`) | `39c3d9b7a08094d46f7044e28c8e26b98a550f10cb204788e006b629a2e0b84b` | `1330f3112da3c7a2a3310048d185741a77ffb7e13e5f3addb0e64482152c219a` | `58e5e2f776abbc032ab1657bafc257bb7c4af2ec5be3c0fb7323d3e67c53a5bf` | `a17d9fb6ac8c52b5eca79b6f183f868ff4558121647b7ebac2b3ad33237e3ea0` | `6df7f78377f0ee8bf07a91d3ac30a9977b11dafeb455f838110babde4ca353ba` | `6e2292dc2ea11e6749939cf78ff02f0452aa2b8c64395b6c4175a95d14ad7297` |

*(Visual inspection of `prefs_default.png` vs `prefs_custom.png` confirms `WpBlue` palette `#000080`/`#000066`, white text, 140% `Large` vs 120%, grey chips with black labels, and hidden `◇` space diamonds in the Reveal Codes pane.)*

### Live WP 8.1 Cross-Play & Cross-Open (`scripts/diff_phase5_m4.py --live-cross-play`)
- **All 9/9 live checks pass** (`--tmpfs /work` files extracted via bind-mounted `/out` + `docker exec cp`, since `docker cp` does not read tmpfs mounts; Motif Save As cleared via `End` + repeated `BackSpace`):
  - **Live A (`01_formatting_and_layout.wcm`):** Auto-compiled (`1,374 B` → `2,758 B`, `7` packets), executed cleanly (`Second Page`, `Pg 2 Ln 1" Pos 4.69"`), saved to `/work/live_m1.wpd`. `diff-wpd` matches every text/attribute/layout code except `Tab ()` (`[Tab]` vs WP 8.1 `[Hd Left Ind]`).
  - **Live B (`wordexact`-recorded `recorded.wcm`):** Auto-compiled (`1,012 B` → `1,638 B`, `7` packets), executed cleanly (`Rec Bold` / `Centered`, `Pg 1 Ln 1.19" Pos 4.56"`), saved to `/work/live_recorded.wpd`. Same sole `[Tab]` vs `[Hd Left Ind]` delta.
  - **Live C (`reference/phase5_m4_probes/recorded_probe.wcm`):** Played cleanly in both `wp-cli` and live `xwp` (`Page 2`, `Pg 2 Ln 1" Pos 4.49"`). Same sole `[Tab]` vs `[Hd Left Ind]` delta.
  - **Live D (local shipped macros & summary):** `transpos.wcm` (`"ab"` → `"ba"`), `capital.wcm` (`"hello"` → `"Hello"`), and `with_summary.wpd` decode all pass.
  - **Live E (`summary.wpd` cross-open):** Live `xwp` opens `summary.wpd` (`GAMMA beta gamma`) and renders all `0x12` fields accurately inside `File -> Properties -> Document Summary...`.
- **`wp-gui --prefs ... --macro ... --dump-canvas`:** Passes (`rgba_sha256 = 712a5de6d50e1890758ea6ad4fd67a62e290000a8d55891a5560127bf9633b5b`), visually verified with `WpBlue` theme, suppressed Reveal Codes space diamonds, and appended macro output.

### Workspace Tests, CI & Regressions
- `cargo test --workspace`: **71/71 passed, 0 warnings** (`wp-cli` 8, `wp-core` 38 + 7 `wpd_roundtrip`, `wp-gui` 10, `wp-render` 8).
- **Cross-platform CI (`.github/workflows/ci.yml`):** Verified green on GitHub Actions run [`52656902708`](https://github.com/skgsara/wordexact/actions/runs/52656902708) (`0121828`): **58/58 `[MATCH]`**, `0` `[MISMATCH]` bit-for-bit across `ubuntu-latest` and `windows-latest` (5 Phase 3 + 29 Phase 4 + 6 Phase 5 M1 + 6 Phase 5 M2 + 6 Phase 5 M3 + 6 Phase 5 M4 digests).

## Shipped macros, unknown commands and live checks (2026-12-31)

**Unknown commands are reported.** A command the engine does not have was skipped without a
word and the run counted as a success. Now each such command is named once in `messages`
("unknown command JustifyAll: skipped") and listed in `MacroRunResult::unknown_commands`;
`wp-cli play-macro` prints the list and `"ok": false` when it is not empty, and the window's
status line names them.

**All 28 US macros shipped with WP 8.1 parse** (16 before). The forms that were missing:

| Form | Example from WP's macros |
|---|---|
| a parameter left out, also the first | `FileSave(; ; Prompt!)`, `XDialogAddText("D";"T";32;20;;;;"text")` |
| a list between braces, over several lines | `ForEach(Place;{` newline `"Top Left";` newline ... `})` .. `EndFor` |
| a question mark inside a label | `Call(EveryThingOK?@)` |
| whole-number division and remainder as words | `50 + (20 * (Width DIV 87))`, `a MOD b` |
| `Declare` without parentheses, with sizes | `Declare Month[1,3]` |
| `Case` and `Case Call` | `Case Call(Kind;{1; One@; 2; Two@}; Other@)` |
| several named values between braces | `{Spacing:ColumnWidth; SpacingDef: Fixed!; ...}` |

`ForEach`, `Case`, `Case Call` and `DIV` also run. A parameter that is left out counts as not
given. Played without a window, 7 of the 28 macros use only known commands, 17 name unknown ones
and 4 run into the step limit, because they wait in a loop for a dialog that never answers.
25 command names are reported as unknown in these runs: `XDialog*` (13 names), `AppExecute`,
`ButtonBarSelect`, `GetString`, `Hypertext`, `HypertextCreate`, `LineCenterEnd`, `NotFound`,
`OnNotFound`, `StyleCodes`, `StyleEditBegin`, `TableDisableCellLocks`. Commands behind a dialog
that never opens are not reached, so the full list is longer.

**Commands added, each checked by playing the same macro in live WP 8.1 and in wordexact** and
comparing the text and the formatting codes of the two saved files (letters without regard to
case, because WP's QuickCorrect capitalises the first letter of a sentence; WP's undo text and
`0x88` left out):

| Commands | What WP 8.1 wrote | Result |
|---|---|---|
| `JustifyLeft`, `JustifyCenter`, `JustifyRight`, `JustifyFull`, `JustifyAll` | `D3 05` with 00, 02, 03, 01, 04 at the **start of the paragraph**, also when the command comes in the middle of a line | equal |
| `LineCenter`, `LineFlushRight` | `E0 40`, `E0 80` at the cursor | equal |
| `PosLineBegin`, `PosLineEnd`, `PosLineVeryBegin`, `PosLineVeryEnd`, `PosDocVeryTop` | text typed after each lands at the same place | equal |
| `Display (Off!)` | nothing in the document | equal |
| `FileNew`, `SwitchDoc (n)` | two documents, each gets the text typed while it was current | equal, both files |
| `Close (No!)`, `CloseNoSave ()` after `FileNew` | back in the first document | equal |

`PosDocVeryBottom` does not exist in WP 8.1 ("does not exist in the product interface
description"). `Close` on the only document leaves WP without a document window; wordexact then
starts an empty document and says so in `messages`. In the window, `Close` and `SwitchDoc` from a
macro are not connected yet and report that. `MacroStatusPrompt` is accepted without effect; it
was not played in WP.

`FileSave (name; WordPerfect_60!; Yes!)`, the form WP's own macros use, wrote an encrypted file:
the format was taken for a password. Only a string in that place is a password now.

## Blocks and the cursor (live WP 8.1, 2027-01-01)

Each line is a macro played in WP 8.1 and in `wp-cli play-macro`; the codes and the text of the
two saved files were compared as above. Start text `aaa bbb ccc ddd` unless another is given.

| Macro | WP 8.1 | wordexact |
|---|---|---|
| `PosLineBegin`, `SelectMode (On!)`, `PosWordNext`, Bold, `PosWordNext`, Italics, `SelectMode (Off!)` | `[Italc On][Bold On]aaa [Bold Off]bbb [Italc Off]ccc ddd`: the block stays after a toggle and grows with the next cursor command | equal |
| `PosWordNext`, `SelectMode (On!)`, three `PosCharNext`, `SelectDelete`, `Type ("Z")` | `aaaZ ccc ddd`: `bbb` is gone, and one of the two spaces | `aaa Z ccc ddd` |
| `SelectMode (On!)` at the line start, `PosLineEnd`, `PosWordPrevious`, Underline, `Type ("Q")` | `Qddd`: text typed while a block is on takes its place | equal |
| block over a line end, `EditCopy`, `SelectMode (Off!)`, `PosDocBottom`, `EditPaste` | pasted with a space in front of it | pasted without |
| Bold, `alpha beta`, Bold, Enter, `LineCenter`, `gamma`; then `PosDocTop` `1`, `PosLineDown` `PosLineBegin` `2`, `PosDocVeryTop` `3`, `PosLineDown` `PosLineVeryBegin` `4` | `3[Bold On]1alpha beta[Bold Off][HRt]42[Hd Center on Marg]gamma`: Top and Begin stand behind the codes and in front of an alignment code, the Very forms in front of everything | equal |
| `PosDocTop`, two `PosCharNext`, Bold, `X` in a heading `Title words` | `[Bold Off]TiXtle[Bold On] words`: the cursor was behind all codes of the style | equal |
| `JustifyRight`, `one`, `LineFlushRight`, `two` | `[Just]onetwo`: no code | equal |
| `JustifyCenter`, `five`, `LineCenter`, `six`, `LineFlushRight`, `seven`, Enter | `[Just]fivesix[Hd Flush Right]seven[HRt]`: no code for Center, and no `0x88` at the end | equal |
| `PosWordNext` on line 2, `SelectLineBegin`, `SelectDelete`, `Z` | `Zeee fff` | equal |
| `PosDocBottom`, `PosWordPrevious`, `SelectParagraphPrevious` twice, `SelectDelete`, `Z` | two paragraph starts back: `aaa bbb ccc[HRt]Zhhh` | equal |
| `SelectMode (On!)`, two `PosWordNext`, `PosSelectTop`, `PosSelectBottom`, `SelectMode (Off!)`, `Z` | `aaa bbb Zccc`: the cursor goes to an end of the block, the block stays | equal |
| `SelectWordNext` twice, `SelectDelete` | `ccc` | equal |
| `PosWordNext`, `SelectLineEnd` or `SelectDocBottom`, `SelectDelete` | the rest of the line or document and the space in front of it | the space stays |
| `Typeover (On!)`, `XY`, `Typeover (Off!)`, `Q`; at the last letter of the line `Typeover (On!)`, `123` | `aaa XYQb cc123`: letters are typed over, the line end is not | equal |
| `LineCenter`, `mid`, `LineCenterEnd`, `after`, Enter | `E0 40` `mid` `89` `after` `[HRt]`; Reveal Codes shows `[End Cntr/Align]` for the byte `89`, and the line gets no `0x88` | equal |
| `Title`, `StyleSystemOn (Heading1Style!)` | WP's Heading 1 around the line | a Heading 1, with wordexact's style packet |
| `InsertFilename`, `InsertFilenameWithPath` | `D4 2E` .. `D4 2F` each | equal codes; WP also took the space typed in front of each |
| `LineHeight (Fixed!; 0.5")` | the macro stopped in WP (wrong parameters) | not built |

WP's "one space too many" rule (rows 2, 4, 13 and the file names) was seen four times and is not
understood well enough to copy: after `SelectDelete`, `EditPaste` and the insertion of a file
name WP removed or added one space beside the place.

New in the engine for this: `SelectMode` is a state that cursor commands respect; `SelectDelete`;
`Select` + any cursor command name (`SelectDocBottom`, `SelectLineBegin`, `SelectLineEnd`,
`SelectWordNext`, `SelectParagraphPrevious` and so on); `PosSelectBottom`; `Typeover`;
`LineCenterEnd`; `StyleSystemOn` for the headings; `InsertFilename`, `InsertFilenameWithPath`.

The commands of the 28 shipped macros that were unknown at this point (dialogs, searching, borders,
styles, notes, cells) have been built since; see [note 40](40-tools-menu.md), section 6.

## Lines, tabs and the clipboard in macros (live WP 8.1, 2027-01-01, third round)

The names and parameters of WP's macro commands are in its own macro help (`wpmcus.hlp`; nothing of
it is in this repository). Commands built and compared in this round, each in
`scripts/wp_code_probe.py --ours`:

| Command | Here |
|---|---|
| `TabKey`, `Tab`, `TabInsert`, `ShiftTabKey` | the rules of the Tab key ([note 18](18-native-outline-encoding.md)) |
| `TabSet (Relative!; {2i; TabCenter!; 3i; TabRightDot!})` | WP's list form; places count from the left edge of the paper |
| `PosLineBeg`, `PosLineEnd`, `PosLineUp`, `PosLineDown` | by the lines of the page where the program has fonts (`wp-cli`, the window), no longer by paragraphs |
| `EditCopy`, `EditCut`, `EditPaste` | the codes stay with the text |
| `UnderlineSpaces`, `UnderlineTabs`, `ThousandsSeparator`, `Kerning`, `EndCenterOrAlignment`, `HyphenSoft`, `ParagraphIndent`, `ParagraphHangingIndent` | the codes of [note 32](32-format-menu-codes.md) |
| `AttributeAppearanceToggle`, `AttributeRelativeSizeToggle`, `AttributePositionToggle` in a heading of WP's own | changes the automatic style in WP's form (note 18) |

`PosDocTop` and `PosLineBeg` now pass the marks of WP's undo text too, so they stand inside the
heading at the top of a file made by WP, as in WP.

Added in the review of this round: `StyleOn (Heading1Style!)` to `Heading5Style!`; `TabLeft (Normal!)` writes
the hard tab `E0 10`; `Type` writes `-` as the Hyphen code `84`, as the key does; `PosCharNext`,
`PosCharPrevious`, `DeleteCharNext` and `DeleteCharPrevious` pass codes while Reveal Codes is closed
(note 18, section 11). `Undo` and the place of `LineSpacing` are in note 40.

## The shipped macros, recording and the command list (live WP 8.1, 2027-01-02)

**The 28 shipped macros.** `scripts/check_shipped_macros.py` plays them in both programs and compares kind and order
of the codes and the text. Dialogs are answered in the source, several macros with several answers, and
WP's `draft.wpg` stands for pictures that are not in our copy of WP: 45 cases, all equal. Not compared: every value inside
the codes of boxes; the codes `E2 00` and the line marks that only WP's own formatter writes. Macros that only
open a dialog, a file or another program have no document to compare; the script names them.

**Recording.** The recorder compares the document before and after each action (`macro_record.rs`) and writes WP's commands:
`TableCreate` and `TablePosition`, rows, columns and cells with their formats, `FootnoteCreate ()` up to `Close ()`, `HeaderA (Create!)`,
`CommentCreate`, `TextBoxCreate`, `EquationCreate` with `BoxEnd`, `BoxCreate` with `BoxImageRetrieve`, `BoxEdit` and
`GraphicCreateChart`. 20 recorded macros were played in live WP: 19 gave the same codes as the document they were
recorded from, the 20th differs only in WP's own marks at the end of a wrapped line. Shapes become a remark: WP's recorder ignores drawing
on the page, and its macro language has no command for it. While WP records, clicks into the text do nothing.

**The command list.** WP's compiler knows 2,103 names. 1,178 of them are unknown here (1,469 before). 1,315 are described in
WP's macro reference; of these 446 are unknown here (729 before), 169 of them commands that open a dialog and do nothing in
`wp-cli`; most of these open in the window. What is left is mostly about preferences, toolbars, menus, links between programs and sound.

**Rules found on the way**

- Codes go into a style only between `StyleCodes` and `SubstructureExit`. What stands outside changes the document.
- `StyleDelete (..; LeavingCodes!)` leaves plain codes in place of the style.
- `BookmarkCreate` calls its parameter `Name`, `CounterSetValue` takes one value for each level, and `OutlineStyleSelect` wants
  the word `BulletsOutlnStyle!` and not a name.
- A box that hangs at a paragraph or a page has its code at the start of the paragraph, behind those that are there.
- `CounterSetMethod` writes `D9 00` with the first level and the methods.
- `OutlineFamilyDragUp` and `...Down` lose text in WP itself. They are not built.
- A macro with more than about 50 test cases ends WP 8.1 itself, so `scripts/wp_code_probe.py` plays 25 at a time. `CaseToggle` on a
  block ends it too.

**Not equal.** In the window a box that is put in gets its code at the cursor. Attributes over several cells are
written in each cell; WP writes one pair. `InitialCodesDoc` with `FontSize` has no effect in WP and has one here. WP reads a
whole number with the letter `c` (`2c`) as a plain number and only `2.0c` as centimetres; here both are centimetres. The
file `macro_params.rs` holds names of parameters and choices as WP's macro language has them, without any text of WP's help.

## The review of 2027-01-02 (own cases in live WP 8.1)

An independent review played about 300 further cases in both programs. What it found and repaired:

**Places of codes.** 145 pairs of two commands for a paragraph or a page give the same codes now (126 before). A new code
takes the place of one of its kind beside it, also for tab sets, Force Page, paragraph spacing, First Line Indent, margin
adjustments, headers and watermarks. Margins stand behind the margins and bookmarks that are there, in front of all other
codes; the others stand behind the codes the paragraph begins with, attributes and bookmarks too. `HeaderA (Off!)` and
`WatermarkA (Off!)` take a header away that the same place has put in, and write a code only where one from further in
front is in force. WP's window puts codes at the same places (checked with Ctrl+E and Ctrl+R in the middle of a line), so
the window does this too (`settle_captured_codes` in `code_place.rs`).

**Inside of a note, a header, a box or a style** WP has no commands for files: `FileSave` ends the macro. wordexact wrote the
note alone into the file of the document before; now it stops as WP does.

**Other macros.** `Run`, `Nest` and `MacroFilePlay` play a macro and go on behind it, `Chain` plays one when the macro has
ended. The other macro has variables of its own. WP wants it to be compiled; wordexact plays the source too. Four macros
deep at most (`macro_nest.rs`).

**Calculation.** `DefaultUnits` has no influence on sums with a measurement: `1.5" + 2` is two WP units more in every case.

**Files.** `FileChangeDir` holds for the names without a folder that follow. `FileCopy` of a file onto itself and a copy or a move
onto an open file are refused.

**Recording.** The recorder of live WP was watched key by key. It writes `PosCharNext ()`, `SelectWordPrevious ()`,
`SelectMode (State: On!)`, `Indent ()`, `HardPageBreak ()` and so on. wordexact did not write moves, font sizes, columns,
outlines, tab sets and paragraph settings at all, so a recorded macro put attributes on the wrong text, and
it wrote `MarginLeft (Margin: ...)`, which WP does not compile. Both are repaired (`macro_record_codes.rs`). Seven recorded
sessions were played in live WP: the codes are those of the window, apart from WP's own signs (line ends, curly marks,
`D0 1A` twice at the end of columns). As in WP, a click into the text does nothing while a macro is recorded.
Not recorded: shapes, suppressing, page numbers and what is done in dialogs that have no command here.

**The view.** `ViewDraft`, `ViewPage`, `DisplayZoom`, `Zoom50` to `Zoom200` and `ZoomToFullPage` change the window. Some 45 other
commands about bars, windows and the screen are known but do nothing (`OF_THE_WINDOW` in `macro_wider.rs`).
