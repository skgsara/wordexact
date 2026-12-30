# Phase 8: 9-Platform Build & Bit-Exact Parity Matrix

Clean-room notes documenting Phase 8's pure-integer renderer conversion, statically bundled FreeType `2.13.2` with Linux ELF symbol isolation, 32-bit overflow audit & hardening, optional Linux `no-pango` FLTK build + 32-row strip-blitting `< 16 MiB` Peak RSS optimization, and live 7-platform bit-exact GitHub Actions CI matrix (plus 2 opt-in macOS targets).

## 1. Pure-Integer Rendering & Scaling (`wp-render`, `wp-gui`)

Eliminated all remaining `f32`/`f64` rounding from `crates/wp-render/src/` to remove x87 80-bit intermediate precision, FMA contraction, and libm rounding drift across `i686`, `armv7`, `aarch64`, and `x86_64`:

- **`ScaleRatio`** (`crates/wp-render/src/renderer.rs`): reduced rational `num / den` scale factor (`ONE`, `new`, `from_percent`, `fit`, `is_one`, `scale_i32`, `scale_u32`, `unscale_px_to_wpu`) backed by `gcd_u64`, `div_round_half_away` (`i128`), and `div_round_half_away_u128` (`u128`).
- **`RenderConfig::reveal_codes_ratio_bps: u16`** (default `2800`, deriving `Eq`) + `reveal_codes_split_y()` replacing `reveal_codes_ratio: f32`. CLI (`--reveal-codes-ratio`) and JSON (`"reveal_codes_ratio"`) boundaries in `wp-cli` convert at the edge.
- **`reveal_chip_tip_inset(row, h, tip_w)`** (`crates/wp-render/src/buffer.rs`): integer replacement for the dead float vars in `draw_reveal_chip()` (0 pixel differences vs prior `f32` formula across `h = 6..40`).
- **`wp-gui` ruler & session sync:** `crates/wp-gui/src/ruler.rs` (`wpu_to_ruler_x`, `ruler_x_to_snapped_wpu`, `i64` metric tick loops) and `crates/wp-gui/src/state.rs` (`reveal_codes_ratio_bps`) use `ScaleRatio` and integer math directly.
- **Verification:** `rg -n '\bf32\b|\bf64\b|\.round\(|\.floor\(|\.ceil\(|\.fract\(' crates/wp-render/src/` returns **0 matches**.

## 2. Bundled FreeType `2.13.2` & Linux ELF Symbol Isolation

Previously, CI relied on OS-provided FreeType versions (e.g., Ubuntu `2.14.2`, Windows vcpkg `2.15.0`), creating cross-platform rasterization drift risk and requiring `vcpkg`/`brew` installs.

- **Pinned source build:** Replaced `freetype-rs = "0.39"` with `freetype-sys-nopng = { version = "0.24.0", default-features = false }` (`default = ["bundled-freetype"]` in `crates/wp-render/Cargo.toml`). Compiles pinned FreeType **`2.13.2`** from C via `cc` with built-in zlib, zero `libpng`, zero `libz-sys`, zero `cargo:rustc-link-lib=z` (avoiding Windows MSVC link issues), zero ARM `.S` assembly, and zero `pkg-config`/`vcpkg`/`brew` dependencies.
- **Safe RAII wrapper (`crates/wp-render/src/ft_ffi.rs`):** Implements `FtError`, `FtLibrary` (`Rc<FtLibraryInner>`), `FtFace` (guaranteed drop before `FT_Library`), `FT_Library_Version` reporting (`freetype_version()` surfaced in `wp-cli` JSON and `wp-gui --dump-canvas` / `--smoke-dump-canvas`), and `CString` path validation.
- **32-bit & LLP64 portability:**
  - `FT_Bitmap.pixel_mode` (`c_char`: `i8` on x86, `u8` on ARM) is normalized via `as u8`.
  - `FT_F26Dot6` (`c_long`: `i32` on Windows and 32-bit Linux, `i64` on 64-bit Linux/macOS) is validated via `FT_F26Dot6::try_from`.
- **Linux ELF symbol isolation (`crates/wp-gui/build.rs`):** FLTK's dynamic `libXft.so.2` / `libpango` imports `FT_*` from system `libfreetype.so.6`. On Linux, `build.rs` emits `hide_ft.map` and `-Wl,--version-script=...` marking `FT_*`, `FTC_*`, `TT_*`, `T1_*`, `PS_*`, `AF_*`, and `ft_*` as `local:`.
  - **Debian `bookworm` GNU `ld` 2.40 quirk:** `global: *;` must precede `local:` in version scripts (`ld.bfd` 2.40 rejects `local:` before `global:` with `syntax error in VERSION script`). Reordered to standard `global: *; local: ...;`.
  - **Verified:** `nm -D target/debug/wp-gui | grep -E ' [TW] FT_'` (and `arm-linux-gnueabihf-nm -D` on `armv7`) is empty across default `x86_64`, `aarch64`, `i686`, `armv7`, and `no-pango` builds.

## 3. 32-Bit Overflow Audit & Hardening

Hardened integer arithmetic and allocations across `wp-core`, `wp-render`, and `wp-gui` for 32-bit targets (`i686`, `armv7`):

| Crate / File | Hardening Applied |
| --- | --- |
| `crates/wp-core/src/wpd/prefix.rs` | `try_from`, `checked_add`, `checked_mul` across `WpdPrefix::parse`, `subdocument_stream_bytes`, `make_subdocument_data`, `make_page_num_format_data`, `parse_style_data`, `doc_area_slice`, `serialize_with_doc_area`, and `parse_document_summary`. |
| `crates/wp-core/src/wpd/stream.rs` | `checked_add` in `decode_document_area`; `checked_add` + `u16::try_from` in `push_variable`. |
| `crates/wp-core/src/hash.rs` | Zero-allocation streaming 64-byte block `sha256_hex` with stack `[0u8; 128]` tail finalizer and `checked_mul(8)`, tested across boundary lengths (`55, 56, 63, 64, 65, 128, 1024`). |
| `crates/wp-core/src/layout.rs` | Replaced `(idx as isize + delta).max(0) as usize` with `idx.checked_add_signed(delta).unwrap_or(0)` in `shift_page_tokens` and `shift_checkpoint_tokens`. |
| `crates/wp-core/src/units.rs` | Clamped `Wpu::to_pixels` `i64` quotient to `i32::MIN..=i32::MAX`. |
| `crates/wp-render/src/buffer.rs` | Added `PixelBuffer::try_new` and `checked_rgba_len` validating `i32::try_from`, `usize::try_from`, `checked_mul`, **and `isize::try_from(len)`** (preventing `RawVec` capacity-overflow panics on 64-bit targets for `i32::MAX x i32::MAX`), plus `checked_mul`/`saturating_sub` in `save_rect_rgba`, `restore_rect_rgba`, `blit_glyph`, `blit_cached_glyph`, and `fill_rect`. |
| `crates/wp-gui/src/canvas.rs` | Guarded partial and full-frame strip `stride`, `row_bytes`, `strip_max_len`, `x_byte_off`, `start`, and `end` offsets with `checked_mul`/`checked_add`. |

Unit tests added: `phase8_32bit_overflow_guards_reject_malformed_wpd_and_extreme_wpu` (`wp-core`) and `phase8_bundled_freetype_version_integer_scaling_and_overflow_guards` (`wp-render`).

## 4. Optional Linux `no-pango` Build & `< 16 MiB` Peak RSS Optimization

Added `[features] default = []; no-pango = ["fltk/no-pango"]` in `crates/wp-gui/Cargo.toml`:

- **Shared library footprint:** Zero `libpango`, `libcairo`, `libharfbuzz`, `libglib`, or `libpixman` dependencies; `ldd` drops to **25** shared libraries (`24` staged + loader). Note: `libfreetype.so.6` remains indirectly mapped by `libXft.so.2`, isolated from bundled FreeType `2.13.2` by `hide_ft.map`.
- **Release binary size (`no-pango`, stripped LTO):** `wp-gui` = **`3,644,344 B` (`3.5 MiB`)** (`text=3,520,678`, `data=119,944`, `bss=19,401`), `wp-cli` = **`3,465,936 B` (`3.4 MiB`)**.
- **Two root causes discovered and fixed during `16 MiB` Docker benchmarking:**
  1. **`scripts/bench_phase7_vs_xwp.py` missing fontconfig mounts:** In `debian:bookworm-slim`, `fltk/no-pango` (`libXft` + `libfontconfig`) exits `1` (`Unable to find fonts. Check your FontConfig configuration.`) unless `/etc/fonts`, `/usr/share/fonts`, and `/var/cache/fontconfig` are present. Fixed `wordexact_container_cmd()` to mount host fontconfig directories read-only when present.
  2. **FLTK Xlib `static` conversion buffer (`1,888 KiB`):** With fontconfig properly mounted, `strace -e trace=mmap -k` revealed FLTK's `Fl_Xlib_Graphics_Driver_image.cxx` (`innards`) allocates a permanent `static STORETYPE *buffer` sized to the single-call height (`850 × 568 × 4 = 1,931,200 B`), pushing `VmHWM` to `16,688–16,728 kB` (`16.30–16.34 MiB`). Adding **`BLIT_STRIP_ROWS = 32`** horizontal strip-blitting to both the partial dirty-rect and full-frame paths in `crates/wp-gui/src/canvas.rs` caps both FLTK's static buffer and the local `scratch` buffer at `<= 108,800 B` (`~106 KiB`), dropping `VmHWM` by **`~1.7 MiB`** with zero pixel changes.

### Constrained `16 MiB` Benchmark (`no-pango`, Release, Full Host Fontconfig Mounted)

Run via `python3 scripts/bench_phase7_vs_xwp.py --wordexact-only --cpu-cap 0.10 --mem-cap-mb 16 --trials 3 --out-dir reference/phase8_bench_nopango` (`debian:bookworm-slim` cgroup v2, `--cpus=0.10`, `--memory=16m`, `--memory-swap=16m`, `/usr/share/fonts/X11/Type1`, **every trial `ok=true`, `oom_killed=false`, `saved_wpd_bytes=1568`**):

| Metric (median of 3 trials) | `wordexact` `no-pango` (release, `x86_64`) | Notes |
| --- | ---: | --- |
| Cold startup wall / CPU | `983.67 ms` / `90.00 ms` | 3/3 `ok=True`, `"wordexact — Document1"` |
| Cold startup Peak RSS (`VmHWM`) | **`14.61 MiB` (`14,960 KiB`)** | Down from `19.50 MiB` (Phase 7 Pango) |
| Cold startup `RssAnon` / `RssFile` | `4.66 MiB` / `9.95 MiB` | `4,776 KiB` / `10,184 KiB` |
| Open `phase5_multipage.wpd` wall / CPU | `972.07 ms` / `90.00 ms` | 3/3 `ok=True` |
| Type 120 chars wall / CPU | `564.48 ms` / `70.00 ms` | — |
| Scroll (`PgDn`×3 / `PgUp`×3) wall / CPU | `1,420.12 ms` / `100.00 ms` | — |
| Reveal Codes toggle wall / CPU | `1,168.17 ms` / `10.00 ms` | — |
| Save `.wpd` (`Ctrl+S`) wall / CPU | `1,034.16 ms` / `0.00 ms` | 3/3 `saved_wpd_bytes = 1568` |
| Interactive Peak RSS (`VmHWM`) | **`14.93 MiB` (`15,288 KiB`)** | Down from `19.68 MiB` (Phase 7 Pango) |
| Interactive `RssAnon` / `RssFile` | `5.04 MiB` / `9.89 MiB` | `5,164 KiB` / `10,132 KiB` |
| 5-doc MDI Peak RSS (`VmHWM`) | **`15.24 MiB` (`15,608 KiB`)** | **`+0.31 MiB` (`+320 KiB`)** for 4 extra docs |
| 5-doc MDI launch + cycle wall | `3,885.64 ms` | `oom_killed=false` |
| PDF / PS export (`wp-cli`) | `983.05 ms` (`15,361 B`) / `1,007.31 ms` (`10,795 B`) | Both `ok=True` |

All Phase 3 (4/4, `diff_pixels=0`), Phase 6 (5/5, `diff_px=0`), and Phase 7 MDI (5/5 debug & release) `Xvfb` tests pass cleanly on both default Pango and `no-pango` builds.

## 5. 9-Platform Build & Bit-Exact Parity Matrix

Two portable CI fixes were uncovered and resolved during Phase 8 bring-up:
1. **Debian `bookworm` CMake version (`scripts/ci_linux_i686.sh`, `scripts/ci_linux_armv7.sh`):** `fltk-sys 1.5.24` requires CMake `>= 3.28`, while `bookworm` main ships `3.25.1`. Both scripts install `cmake` (`3.31.6-2~bpo12+1`) from `bookworm-backports`.
2. **Windows MSVC linker shadowing (`.github/workflows/ci.yml`):** Running `shell: bash` after `ilammy/msvc-dev-cmd@v1` executes Git Bash's `/etc/profile`, prepending `C:\Program Files\Git\usr\bin` ahead of MSVC `link.exe`. Switching the Windows MSVC step to `shell: pwsh` preserves MSVC's `PATH`/`LIB`/`INCLUDE` untouched.

### Local 3-Architecture Verification
- `linux-x86_64` (native, default + `--extra-wp-gui-no-pango`), Docker `linux-i686` (`i386/debian:bookworm`, `ELF 32-bit LSB Intel 80386`), and Docker `linux-armv7` (`debian:bookworm` cross + `qemu-arm-static`, `ELF 32-bit LSB ARM, EABI5`): all passed **85/85** unit tests, zero dynamic `FT_*` exports, and `scripts/verify_ci_parity.py --expected-freetype 2.13.2` reported **`ALL 58/58 [MATCH] BIT-FOR-BIT (FreeType 2.13.2) ACROSS linux-x86_64, linux-i686, linux-armv7!`**.

### Live GitHub Actions CI Run [`52684111180`](https://github.com/skgsara/wordexact/actions/runs/52684111180) (`0a2dca9`)

All **7 default platforms** + `verify-canvas-parity` succeeded **bit-for-bit across all 58 digests** (`5` Phase 3 `wp-gui` canvas digests + `29` Phase 4 scenario artifact digests + `24` Phase 5 M1–M4 digests) with pinned FreeType **`2.13.2`**:

| Platform | Runner / Environment | Target Triple | Status | Time |
| --- | --- | --- | --- | ---: |
| `linux-x86_64` | `ubuntu-24.04` (native + `no-pango` check) | `x86_64-unknown-linux-gnu` | **PASS** (`58/58` + `no_pango_gui_smoke`) | `1m42s` |
| `linux-aarch64` | `ubuntu-24.04-arm` (native) | `aarch64-unknown-linux-gnu` | **PASS** (`58/58`) | `1m42s` |
| `linux-i686` | `ubuntu-24.04` + Docker `i386/debian:bookworm` | `i686-unknown-linux-gnu` | **PASS** (`58/58`) | `2m4s` |
| `linux-armv7` | `ubuntu-24.04` + Docker `debian:bookworm` / `qemu-arm-static` | `armv7-unknown-linux-gnueabihf` | **PASS** (`58/58`) | `2m56s` |
| `windows-x86_64` | `windows-latest` MSVC `amd64` (`pwsh`) | `x86_64-pc-windows-msvc` | **PASS** (`58/58`) | `2m43s` |
| `windows-i686` | `windows-latest` MSVC `amd64_x86` (`pwsh`) | `i686-pc-windows-msvc` | **PASS** (`58/58`) | `2m51s` |
| `windows-aarch64` | `windows-11-arm` MSVC `arm64` (`pwsh`) | `aarch64-pc-windows-msvc` | **PASS** (`58/58`) | `3m31s` |
| `macos-arm64` | `macos-15` *(opt-in: `include_macos=true`)* | `aarch64-apple-darwin` | Ready / deferred | — |
| `macos-x86_64` | `macos-15-intel` *(opt-in: `include_macos=true`)* | `x86_64-apple-darwin` | Ready / deferred | — |

Key verified cross-platform digests (`verify-canvas-parity` job `163046702033`):
- `freetype_version`: `'2.13.2'` across all 7 platforms
- `fallback_plain`: `b58a765e696f9df8e9be86781de30ac61ab85ac42eae67b674ded204266afad1`
- `type1_reveal` / `native_gui_smoke` / `no_pango_gui_smoke`: `ff0fc7ba29eaed8d2031bce305eae859079e8a0e5d64e36f3352a854c73ba2b7`
- Final verifier line: `ALL 58/58 [MATCH] BIT-FOR-BIT (FreeType 2.13.2) ACROSS linux-x86_64, linux-aarch64, linux-i686, linux-armv7, windows-x86_64, windows-i686, windows-aarch64!`

*(macOS jobs stay opt-in via `workflow_dispatch` `include_macos=true` until GitHub restores hosted macOS runner capacity.)*
