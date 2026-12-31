# Phase 1 Clean-Room `.wpd` Binary Format & Verification Notes

Clean-room specification of the WordPerfect 6/7/8 (`.wpd`) document format verified against:
- The WP 6/7/8/X6 SDK File Format reference tables
- All 9 local reference `.wpd` files (`phase1_oracle.wpd`, `license.wpd`, and the 7 WP documents in `usr/lib/wp8/samples/`: `address`, `form.ltr`, `letter`, `newsletter`, `outline`, `report`, `tables`)
- Live 32-bit WordPerfect 8.1 (`xwp`) running under Docker `--tmpfs` + host `Xvfb`

No proprietary binaries, fonts, or copyrighted sample documents are stored in Git.

## 1. File Header (16 Bytes) & Extended Header (496 Bytes)

All integers are little-endian.

| Offset | Size | Field | Observed / Required Value |
| ---: | ---: | --- | --- |
| `0..4` | 4 | Magic | `FF 57 50 43` (`\xFFWPC`) |
| `4..8` | 4 | `doc_area_ptr` | Byte offset to start of document area (`u32`) |
| `8` | 1 | `product_type` | `1` (WordPerfect) |
| `9` | 1 | `file_type` | `10` (`0x0A`, WP document; `.wpg` uses `22`) |
| `10` | 1 | `major_version` | `2` (WP 6.x–X6) |
| `11` | 1 | `minor_version` | `0` (WP 6.0 samples), `1` (WP 6.1–8.x non-compound) |
| `12..14` | 2 | `encryption_key` | `0` when unencrypted |
| `14..16` | 2 | `index_area_ptr` | `0x0200` (`00 02` LE) in **all 9** WP 6/7/8 documents inspected |
| `16..20` | 4 | Extended header tag | `04 00 00 00` (WP 6.0 samples) or `05 00 00 00` (WP 8.1) |
| `20..24` | 4 | `file_size` | Exact total file length (`u32`); `diff == 0` in all 9 reference files |
| `24..512` | 488 | Reserved / metadata | Preserved verbatim on round-trip; zero-filled for new files |

> **Resolved Phase 0 Note:** Header bytes `14..15` (`00 02`) are confirmed as `index_area_ptr: u16 = 0x0200`. `wp-core::wpd::write_header` now serializes `WpdHeader::index_area_ptr` (default `0x0200`).

> **Critical Invariant:** WP 8.1 relies on `file_size` at offset `20..24` to bound the document area. Failing to update this field on save causes WP 8.1 to treat newly appended content as empty/truncated. On read, `wp-core` slices `[doc_area_ptr .. file_size]` when `doc_area_ptr <= file_size <= bytes.len()`.

OLE Compound Document wrappers (`D0 CF 11 E0`) and encrypted documents (`encryption_key != 0`) are rejected cleanly with typed `WpdError` variants.

## 2. Prefix Index Table & 1-Based Prefix IDs

Immediately at `index_area_ptr` (`0x0200`) sits a 14-byte index header:
- `flags` (`u8`): `0x02` in all 9 files
- `reserved1` (`u8`): `0x00`
- `num_indices` (`u16` LE): total index entries **including** the index header itself (`packet_slots = num_indices - 1`)
- `reserved` (`[u8; 10]`): all zero

Followed by `num_indices - 1` 14-byte packet index records:
- `flags` (`u8`): bit 0 = packet begins with child PID list, bit 1 = packet carries WP text block table
- `packet_type` (`u8`)
- `use_count` (`u16` LE)
- `hidden_count` (`u16` LE)
- `data_size` (`u32` LE)
- `data_offset` (`u32` LE, absolute offset from file start)

**Empirical observations across all 9 reference `.wpd` files:**
- Every single file had `non_sequential = 0`, `overflows_doc_area = 0`, and `end_delta = 0` (packet payloads are packed contiguously from `index_area_ptr + num_indices * 14` directly up to `doc_area_ptr`).
- Empty/deleted index slots (`data_size == 0`, `packet_type == 0x00`) appear in 6 of the 9 files (`license.wpd`: 5, `address`: 1, `form.ltr`: 5, `letter`: 4, `newsletter`: 1, `report`: 16). Preserving slot positions is mandatory because document-area Prefix IDs (PIDs) are **1-based slot indices**.
- An index slot without data still has an offset: slots of type 0 repeat the offset of the previous slot, other types hold the next free offset, and a few files deviate. `wp-core` keeps all of them (see [21-lossless-round-trip.md](21-lossless-round-trip.md)).

### Minimal WP 8.1 Prefix (`WpdPrefix::minimal_wp81`)
For brand-new documents created by `wordexact`, `wp-core` emits a 512-byte header/extended header (`extended_header[0] = 5`) plus these 4 packets, and 5 closing packets on saving (see [21-lossless-round-trip.md](21-lossless-round-trip.md)):
1. PID 1 (`0x55`, flags `0x00`, 80B): Desired Font Descriptor (`"Times New Roman Regular"`, UTF-16LE starting at payload offset 24)
2. PID 2 (`0x25`, flags `0x09`, 6B): Initial Font referencing PID 1, 12pt (`600 WPU` = `0x0258`)
3. PID 3 (`0x30`, flags `0x0B`, 40B, `use_count = 2`): Style Data (InitialStyle)
4. PID 4 (`0x23`, flags `0x08`, 134B): Printer Selection (`WordPerfect Default Printer`)

## 3. Document-Area Token Stream

### Single-Byte Range (`0x00..=0xCF`)
- `0x00`: reserved/deleted byte (`RawSingleByte(0x00)`)
- `0x01..=0x20`: 32 default extended international shorthand characters (`å` .. `ß`). **Quirk:** `0x20` is `ß`, **NOT** ASCII space!
- `0x21..=0x7F`: ASCII printable characters
- `0x80`: Soft Space (`' '`) — spaces MUST always be encoded as `0x80`
- `0x81`: Hard Space (`[HSpc]`)
- `0xC7`: Hard End of Page (`[HPg]`); WP 8.1 itself writes `0xD0 0x09`
- `0xCC`: Hard End of Line (`[HRt]`)
- `0xCF`: Soft End of Line (`[SRt]`)
- Any other `0x82..=0xCE`: preserved verbatim as `RawSingleByte(b)`

### Variable-Length Multi-Byte Range (`0xD0..=0xEF`)
Framed identically as:
```text
<group: u8> <subgroup: u8> <size: u16 LE> <body: [u8; size - 7]> <size: u16 LE> <group: u8>
```
Within `body`: `<flags: u8>`, optional `<num_pids: u8> [pid: u16 LE]*` when `flags & 0x80 != 0`, `<non_del_len: u16 LE>`, non-deletable data, and formatter-specific deletable data.

Key decoded functions (verified in `phase1_oracle.wpd` and `license.wpd`):
- **Margins** (`flags == 0`, `non_del_len == 2`, `u16` LE WPU):
  - `0xD2 0x00`: Left Margin (`[Lft Mar]`)
  - `0xD2 0x01`: Right Margin (`[Rgt Mar]`)
  - `0xD1 0x00`: Top Margin (`[Top Mar]`)
  - `0xD1 0x01`: Bottom Margin (`[Bot Mar]`)
  - Note: WP 8.1 appends a 2-byte deletable field holding the previous margin WPU (e.g., `license.wpd` `0xD2 0x00`: `00 02 00 dc 05 b0 04`). `wp-core` emits the clean 12-byte form without deletable bytes; live WP 8.1 accepts it cleanly.
- **Left Tab** (`0xE0 0x10` hard / `0xE0 0x11` soft, `flags == 0`, `non_del_len == 0`):
  - Empirical live WP 8.1 save (`phase1_oracle.wpd`) emits **`0xE0 0x11`** (soft left tab) with a 2-byte deletable tab stop position in WPU (`0x0708` = 1.5", `0x0960` = 2.0", etc.).
  - `wp-core` encodes `Token::Tab` as the 10-byte `0xE0 0x11` function (`size = 10`, `flags = 0`, `non_del_len = 0`), verified accepted cleanly by live WP 8.1.
- **InitialStyle Open Style pair (`0xDD 0x0A` / `0xDD 0x0B`):**
  - `0xDD 0x0A`: `flags = 0x83`, 1 PID pointing to Style Data (`0x30`), `non_del_len = 3`, `hash = 0x0002`, `system_style = 0x21`.
  - `0xDD 0x0B`: `flags = 0x03`, `non_del_len = 0`, **required 1-byte deletable payload `0x04`**.
  - Cursor invariant: neither live WP 8.1 nor `wp-core::Document` allows moving or deleting left of the leading `[Open Style: InitialStyle]` pair (`Document::min_cursor()`).
- **Formatter-specific tokens preserved verbatim:** e.g., `0xD4 0x5F` (Check As You Go / spellcheck state) and `0xD0 0x04` (variable EOL).

### Fixed-Length Multi-Byte Range (`0xF0..=0xFE`)
Every fixed function opens and closes with the same byte (`0xFF` is invalid):
- `0xF0` (4B): Extended Character — byte order is **`<0xF0> <char_num> <set> <0xF0>`** (`char_num` first, `set` second). Tables: [14](14-typography-layout-charsets.md), section 6.
- `0xF1` (5B): Undo markers (preserved verbatim as `RawFixed`). `00`..`01` enclose deleted, hidden text and `02`..`03` inserted text. A marker without its partner hides everything up to the next one, and WP 8.1 fails on such a file (a synthetic one crashed `xwp` and stopped `wprint`). Backspace and Delete therefore step over hidden text, and deleting a range keeps markers whose partner is outside it (`crates/wp-core/tests/undo_text.rs`).
- `0xF2` / `0xF3` (3B): Attribute On / Off for codes `0..=17` (verified: Italic = `0x08`, Bold = `0x0C`, Underline = `0x0E`). Values with bit 7 set (`>= 18`, "ignore enclosed duplicate") are preserved verbatim as `RawFixed`.
- `0xF4`/`0xF5` (3B), `0xF6..=0xF8` (4B), `0xF9`/`0xFA` (5B), `0xFB`/`0xFC` (6B), `0xFD`/`0xFE` (8B): preserved verbatim.

### Reveal Codes Paired Attribute Semantics
- `Document::delete_backward` and `Document::delete_forward` delete both halves of a paired `AttrOn`/`AttrOff` token (tracking nesting depth, bounded by `min_cursor()`).
- `Document::toggle_attribute` inserts `[AttrOn, AttrOff]` with cursor between when inactive, steps past `AttrOff` when right before it, or splits an active span with `[AttrOff, AttrOn]`.

## 4. Corpus Round-Trip Results (`wp-cli roundtrip`)

All 9 reference `.wpd` documents parsed with zero errors and re-parsed after serialization with `reparsed_tokens_match: true` and `reparsed_text_match: true`:

| File | Input Bytes | Output Bytes | Packets | Tokens | Notes |
| --- | ---: | ---: | ---: | ---: | --- |
| `phase1_oracle.wpd` | 1,425 | 1,411 | 9 | 106 | -14B (7 tabs × 2B deletable WPU stripped) |
| `license.wpd` | 35,139 | 35,133 | 68 | 17,316 | -6B (3 margins × 2B deletable WPU stripped) |
| `samples/address` | 2,532 | 2,532 | 12 | 634 | 2B diff (1 empty slot offset `0` vs cursor) |
| `samples/form.ltr` | 12,796 | 12,796 | 25 | 1,349 | 10B diff (5 empty slot offsets) |
| `samples/letter` | 30,900 | 30,900 | 25 | 1,412 | 8B diff (4 empty slot offsets) |
| `samples/newsletter` | 39,619 | 39,599 | 51 | 3,243 | -20B (deletable bytes stripped) |
| `samples/outline` | 9,297 | 9,297 | 19 | 1,297 | **Byte-for-byte identical** |
| `samples/report` | 10,873 | 10,847 | 32 | 3,382 | -26B (deletable bytes stripped) |
| `samples/tables` | 6,148 | 6,148 | 27 | 361 | **Byte-for-byte identical** |

`wp-cli info --wpd samples/draft.wpg` gracefully reports header-only metadata (`file_type: 22`, `major: 1`, `minor: 0`, `index_area_ptr: 0`).

## 5. Live WP 8.1 (`Xvfb`) Phase 1 Gate Verification

All gate tests copied inputs to writable `/work/` tmpfs paths inside the Docker container (avoiding WP 8.1's read-only bind-mount prompt) and were visually inspected with `Alt+F3` Reveal Codes enabled:

- **Gate A — Round-tripped fresh WP 8.1 save (`roundtrip/phase1_oracle.wpd`):** Opened cleanly with zero errors; identical `Plain text line.`, `After tab Bold Italic Under`, and ITC Galliard 12pt. Pressing `Ctrl+Home` then `Left`×3 kept the red Reveal Codes cursor strictly to the right of `[Open Style: InitialStyle;]`.
- **Gate B — Complex real document (`roundtrip/letter.wpd`):** Full `ECO SERVICES` letterhead, embedded vector logo, Courier 10cpi text, and formatting rendered cleanly with zero error dialogs.
- **Gate C — Edited real WP 8.1 file (`phase1_edited.wpd`):** Inserted `[Lft Mar: 1.50"]`, `Edited by [Bold On]wordexact[Bold Off]![HRt]` via `wp-cli json`. Live WP 8.1 shifted the left margin guideline to `Pos 1.5"` (`Pg 1 Ln 3.05" Pos 1.5"`) and rendered bold `wordexact` cleanly.
- **Gate D — Brand-new document from scratch (`phase1_created.wpd`, 815B):** Opened cleanly with intact `[Open Style: InitialStyle;]` cursor lock (`Left`×3 blocked), `[Lft Mar: 1.25"]` (`Pos 1.25"`), bold `wordexact`, tab, and italic `Italic line`.
- **Synthetic Fixtures (`tests/fixtures/minimal_hello.wpd` 804B, `tests/fixtures/margins_and_attrs.wpd` 905B):** Both clean-room fixtures generated by `wp-cli json` opened cleanly in live WP 8.1, rendering Bold, Italic, Underline, Double Underline, Strikeout, Small Caps, custom margins (1.25"/1.25"/0.75"/1.00"), and `café résumé über Straße piñata — ©`.
