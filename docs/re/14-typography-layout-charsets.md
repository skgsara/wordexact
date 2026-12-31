# Phase 9 Milestone 1 — Typography, Layout Completeness & WP Character Sets

Clean-room specification and live WP 8.1 (`xwp`) verification notes for Phase 9 Milestone 1: M2/M3 layout delta fixes, custom tab stops & dot leaders, indents & Back Tab, hyphenation, Keep Together / Widow-Orphan / Center Page, Advance, Delay Codes, Draft View & Two-Page View, all 15 WP Character Sets (`Ctrl+W`), procedural fallback glyphs, and Box Drawing / Base-14 `Symbol` export.

## 1. Known M2 & M3 Layout Delta Fixes

Both long-standing deltas flagged at the end of Phase 5 M2/M3 were traced to exact WP 8.1 engine rules and fixed in [`crates/wp-core/src/afm.rs`](../../crates/wp-core/src/afm.rs) and [`crates/wp-core/src/layout.rs`](../../crates/wp-core/src/layout.rs) (leaving `phase5_m2_tables_cols_styles.wpd` and `phase5_m3_export_layout.wpd` untouched):

1. **M2 mid-line justification change (`0xD3 0x05`):**
   - **Rule:** Changing justification mid-line (when `current` is non-empty, e.g. switching from `Center` back to `Left` before a `[HRt]`) flushes the current line immediately before applying the new justification, so the subsequent `[HRt]` emits a blank spacer line. Changing justification on an empty line (after `[HRt]`) does **not** emit a blank line.
   - **Result:** Eliminates the 19 px spacer mismatch on `phase5_m2_tables_cols_styles.wpd` (`[VIS-PDF] phase5_m2`: `f1_1px = 0.8863`, prec `0.8495`, rec `0.9266`).

2. **M3 fixed-pitch auto-leading & font-size truncation:**
   - **Rule:** Proportional faces (`IsFixedPitch false`) keep WP 8.1's `+24 WPU` auto leading with rounded `size_50pt / 3` (`10 pt` = `191 WPU`, `12 pt` = `224 WPU`). Fixed-pitch faces (`IsFixedPitch true`, e.g., `Courier-WP`) use **`0 WPU` auto leading** and truncating integer `size_50pt / 3` (`10 pt` `500 / 3 = 166 WPU`, `12 pt` `600 / 3 = 200 WPU`).
   - **Result:** Live WP 8.1 `phase5_m3_export_layout.wpd` visual parity jumped from `f1_1px = 0.7100` to **`f1_1px = 0.8765`** (`+0.1665`, prec `0.8657`, rec `0.8877`), while `phase2_gate` (`0.9335`) and `phase5_multipage` (`0.9905`) remained unchanged.

## 2. Live-Verified Wire Formats & Layout Rules

### 2.1 Tab Sets, `0xE0` Tab/Indent/Alignment Codes, Decimal Align & Dot Leader
- **Tab Set (`0xD3 0x04`):** Decoded/encoded as `TabSetDef { relative: bool, origin_wpu: i32, stops: Vec<TabStop> }`. Relative stops measure from `margin_left_wpu`; absolute stops subtract `margin_left_wpu` during layout resolution (`resolve_next_tab_stop`).
- **Decimal Align Character (`0xD4 0x00`)** and **Dot Leader Character / Spaces (`0xD4 0x1E`):** Stored in `LayoutState` (`decimal_align_char = '.'`, `dot_leader_char = '.'`, `dot_leader_spaces = 1` defaults; dense dots when `spaces = 0`).
- **Live-verified `0xE0` subgroup map (`TabAction` in [`crates/wp-core/src/codes.rs`](../../crates/wp-core/src/codes.rs)):**

| Subgroup(s) | Action | Reveal Label | Notes |
|---|---|---|---|
| `0x00` | `BackTab` | `[Hd Back Tab]` | Pops an immediately preceding plain tab, or outdents `first_line_hang_wpu` by one default tab interval |
| `0x10`/`0x11`, `0x12`/`0x13` | `LeftTab` (plain / dot) | `[LTab]` / `[...LTab]` | `0x10`, `0x12` hard: a left tab at any stop. `0x11`, `0x13` soft: take the kind of the stop (see 27) |
| `0x30` | `LeftIndent` | `[Hd Left Ind]` | Sets `temp_left_indent_wpu` to next tab stop |
| `0x38` | `DoubleIndent` | `[Hd Left/Right Ind]` | Sets **both** `temp_left_indent_wpu` and `temp_right_indent_wpu`, and **immediately updates `line_margin_right` on line 1** |
| `0x40`, `0x42` | `CenterOnMargins` (plain / dot) | `[Hd Center on Marg]` / `[...Center]` | Inline `TabTarget::MarginCenter` (`avail_sub / 2`) |
| `0x50`/`0x51`, `0x52`/`0x53` | `CenterTab` (plain / dot) | `[CTab]` / `[...CTab]` | **Not** Flush Right (`0x80`); aligns segment midpoint to next tab stop |
| `0x80`, `0x82` | `FlushRight` (plain / dot) | `[Hd Flush Right]` / `[...Flush Right]` | Inline `TabTarget::MarginRight` (`avail_sub`) |
| `0x90`/`0x91`, `0x92`/`0x93` | `RightTab` (plain / dot) | `[RTab]` / `[...RTab]` | Right-aligns segment to next tab stop |
| `0xD0`/`0xD1`, `0xD2`/`0xD3` | `DecimalTab` (plain / dot) | `[DTab]` / `[...DTab]` | Aligns first `decimal_align_char` to next tab stop |

- **Same-line `CenterOnMargins` + `FlushRight` quirk:** Earlier `pending_line_just` overwrote `Center` with `Right`, collapsing both runs at the right margin. Modeling both as inline `PendingKind::Tab` items with `TabTarget::{FixedWpu(i32), MarginCenter, MarginRight}` allows `"Phase 9 M1 Typography Showcase"` (dead center) and `"Rev 1.0"` (flush right) on line 0 identically to live `xwp`. Standalone `CenterOnMargins` / `FlushRight` lines suppress double-shifting (`x_offset_wpu = 0`) while still reporting `LayoutLine.justification = Center` / `Right` (preserving `diff_phase5_m2.py`'s `heading1_centered` check).
- **Multi-tab wrapping & drift fix:** `compute_tab_widths_override()` sums overridden preceding tab widths (`prefix_sub`) sequentially (fixing drift across multiple non-Left tabs and realigning subsequent `FixedWpu` Left tabs). `effective_line_end_sub()` shares the exact same simulation with line wrapping across the main body, `layout_region`, and header/footer `push_pending`, so `Decimal` (`12.50`, `1234.50`), `Right`, and `Center` segments never wrap prematurely before shifting left of the target stop.
- **Hard-EOL indent reset:** Both `Token::HardReturn` and `RawVariable` hard-EOL codes reset `cancel_next_hyphen`, `temp_left_indent_wpu`, `temp_right_indent_wpu`, and `first_line_hang_wpu`.

### 2.2 Hyphenation
- `0xD3 0x06`: Hyphenation On/Off (`nd[0] != 0`).
- `0xD3 0x02` / `0xD3 0x03`: Left / Right H-Zone stored in `1/256`ths of page width (verified `12% -> 0x1F`, `5% -> 0x0D`; defaults `10%` / `4%`).
- Single-byte tokens in [`crates/wp-core/src/codes.rs`](../../crates/wp-core/src/codes.rs):
  - `0x82` (`HYPH_SOFT`): `[- Soft Hyphen]` (breaks and draws `'-'` only at wrap).
  - `0x84` (`HYPH_HARD`): `[- Hyphen]` (WP 8.1's breakable typed hyphen; ASCII `0x2D` remains non-breaking `[-]`).
  - `0x86` (`HYPH_SOFT_RETURN`): `[Hyph SRt]`.
  - `0x90` (`HYPH_CANCEL`): `[Cancel Hyph]` (suppresses auto-hyphenation for the next word).
- Clean-room pure-Rust H-Zone auto-hyphenation engine lives in [`crates/wp-core/src/hyphen.rs`](../../crates/wp-core/src/hyphen.rs) (zero new `wp-core` dependencies).

### 2.3 Keep Together, Center Page, Advance & Delay Codes
- **Widow/Orphan (`0xD1 0x06`):** `body = [0x00, 0x01, 0x00, on, prev]`.
- **Center Current Page (`0xD1 0x04`) / Center Pages (`0xD1 0x05`):** `body = [0x00, 0x01, 0x00, on, prev]`; centers body block vertically inside page content bounds (`CurrentOn` applies only to the current page).
- **Conditional End of Page (`0xD4 0x1F`):** `body = [0x00, 0x01, 0x00, lines.max(1)]`.
- **Block Protect On (`0xD4 0x26`) / Off (`0xD4 0x27`):** `0x26` `body = [0x01, 0x02, 0x00, 0xE0, 0x00]`; `0x27` `body = [0x01, 0x02, 0x00, 0xE0, 0x00, 0x03, 0x90, 0x05, 0xE8, 0x00, 0x00, 0x00]`.
  A block that does not fit moves to the next page from the start of the line that holds the On code, also when it is longer than a page; a block that starts at the top of a page runs on. Only the part up to the Off code counts, so a block that ends in a table cell leaves the later rows where they are (WP 8.1 print of six synthetic files and of `6a570d9e5d49`). Neither this nor Widow/Orphan may move a line of parallel columns or a table on its own (`crates/wp-core/tests/page_break_protection.rs`).
- **Advance (`0xD4 0x04` horizontal / `0xD4 0x05` vertical, all 6 modes live-verified):**
  - `mode = 0x00`: signed `i16` LE relative delta (`Left`/`Up` negative, `Right`/`Down` positive).
  - `mode = 0x01`: unsigned `u16` LE absolute position (`FromLeftEdge` / `FromTopEdge`).
- **Delay Codes (`0xD1 0x15` + `0x08` subdocument packet):** `body = [0x80, 0x01, pid_lo, pid_hi, 0x04, 0x00, tag_lo, tag_hi, pages_lo, pages_hi]` (`tag` is an opaque 16-bit instance ID canonicalized to `0` by `wp-cli diff-wpd`). Delays applying the `0x08` subdocument's page codes (e.g., `MarginLeft(1650)` on Page 2) until `pages_to_delay` page breaks elapse.

## 3. All 15 WordPerfect Character Sets (`0..=14`), Fallbacks & Vector/Symbol Export

### 3.1 Authentic WP 8.1 Set Names (`Ctrl+W` Symbols Dialog)
Verified verbatim in [`crates/wp-core/src/wp_charsets.rs`](../../crates/wp-core/src/wp_charsets.rs):
`0` ASCII, `1` Multinational, `2` Phonetic, `3` Box Drawing, `4` Typographic Symbols (retains priority in `unicode_to_wp_extended_char` for legacy round-trip stability), `5` Iconic Symbols, `6` Math/Scientific, `7` Math/Scientific Extension, `8` Greek, `9` Hebrew, `10` Cyrillic, `11` Japanese, `12` User-defined Set, `13` Arabic, `14` Arabic Script.

### 3.2 Empirically Verified Set 3, 6, 7 & 8 Codepoint Indices
Verified by unpacking Corel's `.pfb` files (`WP-BoxDrawing`, `WP-Math`, `WP-MathExtended`, `WP-GreekCentury`) to PFA, rendering unclipped Ghostscript glyph grids, cross-checking `.afm` bboxes, and opening `tests/fixtures/phase9_m1_typography.wpd` in live WP 8.1:
- **Key `EncodingScheme` offset quirk:** `wpco03nd.afm` (`WP 3`), `wphv07n_.afm` (`WP 7 Full 0 228 1`), and `wpce08n_.afm` (`WP 8 Full 0 218 1`) are **0-based** (`WP (set, c)` = PFB/AFM slot `c`). `wphv06n_.afm` declares **`EncodingScheme WP 6 Full 1 238 1`**, so live WP 8.1 maps `WP (6, c)` to AFM `C c` while the `.pfb` encoding vector sits at slot **`c + 1`** (confirmed live on `xwp_p1.png`: `(6, 2) = '≤'` at PFB slot `3`, `(6, 16) = '∩'` at slot `17`, `(6, 57) = '⇐'` at slot `58`).
- **Spot-checked verified mappings:**
  - **Set 3 (`Box Drawing`):** `0..=7` `░▒▓█▌▀▐▄`, `8='─'`, `9='│'`, `10='┌'`, `11='┐'`, `12='┘'`, `13='└'`, `14..=18` `├┬┤┴┼`, `19..=29` double box `═║╔╗╝╚╠╦╣╩╬`, `30..=47` mixed single/double corners/tees, `48..=51` `╴╵╶╷`.
  - **Set 6 (`Math/Scientific`):** `0='−'`, `1='±'`, `2='≤'`, `3='≥'`, `8='÷'`, `15='∈'`, `16='∩'`, `18='∑'`, `19='∞'`, `20='¬'`, `21..=26` `→←↑↓↔↕`, `39='×'`, `40='∫'`, `41='∏'`, `56='⇒'`, `57='⇐'`, `66='∪'`, `67='⊂'`, `68='⊃'`.
  - **Set 7 (`Math/Scientific Extension`):** `4='√'`, `6='∑'`, `7='∏'`, `8='∐'`, `9='∫'`, `10='∮'`, plus vertical delimiter extension pieces.
  - **Set 8 (`Greek`):** `0='Α'`, `1='α'`, `2='Β'`, `3='β'`, `6='Γ'`, `7='γ'`, `8='Δ'`, `9='δ'`, `31='ο'`, `32='Π'`, `33='π'`, `36='Σ'`, `37='σ'`, `39='ς'`, `47='χ'`, `50='Ω'`, `51='ω'`.

### 3.3 Metrics, Zero-Float Procedural Fallbacks & Export
- **AFM Greek/Math width fallback (`crates/wp-core/src/afm.rs`):** When an active AFM lacks a glyph in `U+0370..=U+03FF` or `U+2190..=U+22FF`, `char_width_em()` returns `580` em instead of `default_width` (space width ~`250` em), preventing glyph overlap without altering any existing Latin/WinAnsi digest.
- **Zero-float procedural glyphs ([`crates/wp-render/src/fallback_glyphs.rs`](../../crates/wp-render/src/fallback_glyphs.rs)):** Pure-integer 1-bit monochrome coverage renderer covering Box Drawing / Block Elements (`U+2500..=U+259F`) plus crisp geometric fallbacks (`• ◦ π α Ω ∞ ∑ ∩ → ← ⇐ ≤ ≥ ≠ ± ÷ × ✓`) when Corel/Type 1 faces lack a Unicode cmap match. ASCII `None` is preserved via `u32::MAX` sentinel in `font.rs`. `crates/wp-render/src/` remains strictly **0 floats** (`f32`/`f64`).
- **PostScript & PDF 1.4 export ([`crates/wp-core/src/export.rs`](../../crates/wp-core/src/export.rs)):**
  - Box Drawing (`U+2500..=U+259F`) emits exact integer-centipt vector rectangles (`TF` in PostScript, `re f` in PDF).
  - Non-WinAnsi Greek/Math/Iconic scalars in `ADOBE_SYMBOL_MAP` route conditionally to Base-14 `Symbol` (registered **only** when present; skips `/WE_MakeWinAnsi` in PS and emits `%%DocumentNeededResources: font Symbol`, while PDF emits `/BaseFont /Symbol /ToUnicode` with `/CMapName /WESymbolToUnicode` so `pdftotext` recovers exact Unicode `∑ ≤ ∞ α π Ω`).

## 4. Draft View, Two-Page View & Motif GUI (`wp-gui`)
- **`ViewMode::{Page, Draft, TwoPage}`** in `wp-render` (with `DRAFT_BREAK_GAP_PX = 8`, `PageScreenRect::content_y_offset_wpu`, and 2D `page_rect_for_point(px_x, px_y)`):
  - **Draft View:** Continuous stacked body strips omitting headers, footers, page numbers, and top/bottom blank margin bands; draws a single horizontal rule for soft page breaks and a double horizontal rule for hard page breaks.
  - **Two-Page View:** Side-by-side 2-up spread of complete page sheets with headers/footers and margins scaled via integer `ScaleRatio`.
- **`crates/wp-gui`:** Reassigned `Ctrl+W` to `Insert -> Symbol...` (keeping `File -> Close` on `Ctrl+F4`), added `Shift+Tab`, `F4`, `Shift/Alt/Ctrl/Ctrl+Shift+F7`, `Ctrl+Shift+-`, `Ctrl+F5`, `Alt+F5` (preserving plain `F7` Italic), `--draft`/`--two-page` CLI flags, `"Two Page"` in Display Preferences, interactive `RulerBar` tab markers (`L`/`C`/`R`/`D` + dot-leader dot, click-to-add, 150-WPU drag-to-move, drag-off-to-delete), and 7 Motif dialogs (Symbols with `/` escaped as `\\/` for FLTK `Choice`, Tab Set, Hyphenation, Keep Text Together, Center Page, Advance, Delay Codes).

## 5. Verification Results

| Check | Result |
|---|---|
| `cargo test --workspace` (debug) | **91/91** passed (`wp-cli` 10, `wp-core` 46 + 7 roundtrip, `wp-gui` 16, `wp-render` 12), **0 warnings** |
| `cargo test --workspace --release` | **91/91** passed, **0 warnings** |
| Zero-float audit (`rg '\bf32\b|\bf64\b' crates/wp-render/src/`) | **0 matches** (`ZERO_FLOATS_OK`) |
| `cargo build --release -p wp-gui --features no-pango` | `3.8 MiB`, `FT_SYMBOLS=0`, `25` shared libs, zero Pango/Cairo/HarfBuzz/GLib/Pixman |
| Offline parity scripts (Corel Type 1 fonts) | `diff_phase4_replay`, `diff_phase5_multipage`, `diff_phase5_m2`, `diff_phase5_m3` (`[0,0,0]` GS 100/300 DPI, `missing_text=[]`), `diff_phase5_m4`, `diff_phase9_m1` — **all `[PASS]`** |
| Determinism CI check (`run_ci_parity.py` ×2 + `verify_ci_parity.py`, staged 2-file Charter fonts, incl. `no_pango_gui_smoke`) | **64/64 `[MATCH]`** bit-for-bit (`FreeType 2.13.2`) |
| `tests/fixtures/phase9_m1_typography.wpd` (`2,106 B`, `1464f0319349...`) | Round-trip canonical equal, 3 pages, Page 1 `ml=1200` / Page 2 `ml=1650` (Delay Codes) + centered, PS `/Symbol SF` + `TF`, PDF `/WESymbolToUnicode` + `re f`, `pdftotext` extracts `∑ ≤ ∞ α π Ω`, `[0,0,0]` GS PS↔PDF parity |
| Live WP 8.1 cross-open (`diff_phase9_m1.py --live-oracle`) | **PASS** (`p1_ink_px = 12275`); visual side-by-side match on line 0 center+flush-right, multi-tab Decimal/Right dot-leader rows, line-1 symmetric `DoubleIndent` wrap, and `┌──┐│└─┘`, `—`, `∑≤∞`, `απΩ` |
| Live WP 8.1 M2 & M3 oracles (`diff_phase5_m2.py`, `diff_phase5_m3.py`) | **Both `[PASS]`**; `phase2_gate f1_1px=0.9335`, `phase5_multipage f1_1px=0.9905`, `phase5_m2 f1_1px=0.8863`, `phase5_m3 f1_1px=0.8765` (up from `0.7100`), all GS `[0,0,0]` |
| GUI `Xvfb` suites | `test_phase3_gui_xvfb.py` (`diff_pixels=0`), `test_phase6_gui_xvfb.py` (5/5, `diff_px=0`), `test_phase7_mdi_xvfb.py` (5/5), `diff_phase9_m1.py --gui-xvfb` (`--draft` rc=0 matching `wp-cli` digest `a4a76a88c864`, `--two-page` rc=0, `Ctrl+W` dialog `diff_px=117297`, `Escape`+`Ctrl+Q` rc=0) — **all PASS** |
| Corpus stress tests (`corpus-v1`) | `wp60` **6/6**, `wp61_81_bare` **43/43**, `0` failures, `0` panics, `286/286` pre-WP6 rejected; **49/49** WP 6.0–8.1 `--embed-fonts` PDF export (`1,331` pages, `0` failures) |

## 6. Character sets 1, 4, 5 and 6 read from WP 8.1 (2026-12)

The tables for sets 1, 4 and 5 had been written from memory and were wrong for many codes, both
ways: WP's `(4,32)` `“` and `(4,31)` `”` showed as `„` and `‚`; a typed `Œ` was saved as `(1,88)`,
which WP shows as `Þ`; a typed `°` became a small square. Codes without an entry, such as the ring
`(1,14)` in `52° C`, were dropped.

The tables now follow a chart of every code printed by the real WP 8.1 (`wprint`, "Passthru
PostScript"): set 1 codes 0-239, set 4 codes 0-103, set 5 codes 0-254, set 6 codes 0-238.

- Set 5 follows Zapf Dingbats from code 33 on.
- `°` is saved as `(6,36)`, the degree sign. `(1,14)` from a file also shows as `°` and is saved
  unchanged.
- WP 8.1 has no euro sign. wordexact keeps `(4,72)`, which WP 8.1 draws as a circled U.
- Codes with no single Unicode character, and set 6 codes above 122 except 136-139, have no entry.
  A character without an entry shows as `□` on the page and in exported text instead of vanishing.
  It is saved unchanged.
- `(4,54)` and `(4,55)` (`ﬁ`, `ﬂ`) and `(1,152)` and `(1,153)` (`Ł`, `ł`) printed blank in the chart; their
  entries are not confirmed by it.

Sets 2, 7 and 9-14 were not checked. Files saved by earlier wordexact versions hold the old codes, so
some symbols in them now show as they always did in WP.

The fixture `phase5_m3_export_layout.wpd` held the old codes for `“`, `”` and `‘`; its three code bytes
were corrected.

Regression tests: `crates/wp-core/tests/wp_characters.rs`.
