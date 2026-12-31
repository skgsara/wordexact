# Phase 6: Authentic WP 8.1 Motif GUI & Clean-Room Icon Set (`wp-gui`)

Clean-room documentation for the Phase 6 desktop shell upgrade inside [`crates/wp-gui`](../../crates/wp-gui), keeping [`crates/wp-core`](../../crates/wp-core) and [`crates/wp-render`](../../crates/wp-render) untouched so all 58/58 Linux ↔ Windows CI bit-exact digests remain unchanged.

---

## 1. Window Chrome & Geometry

All bar heights and Motif base colors live in [`crates/wp-gui/src/main.rs`](../../crates/wp-gui/src/main.rs) and [`crates/wp-gui/src/ruler.rs`](../../crates/wp-gui/src/ruler.rs):

| Band / Widget | Constant | Value | Notes |
| --- | --- | --- | --- |
| Menu Bar | `MENU_H` | `26 px` | 8 classic menus (`File`, `Edit`, `View`, `Insert`, `Format`, `Tools`, `Window`, `Help`) |
| Toolbar | `TOOLBAR_H` | `30 px` | 22 icon buttons, 6 etched vertical dividers, pale-yellow QuickTips |
| Property Bar | `PROPBAR_H` | `28 px` | Context-sensitive Font/Size/B/I/U/Justification/Spacing/Style/Zoom/Font-dialog controls |
| Ruler Bar (optional) | `RULER_H` | `24 px` | Hidden by default; toggled via `View -> Ruler Bar`, `Alt+Shift+F3`, or `--ruler` |
| Canvas Bezel | `CANVAS_BEZEL_PX` | `2 px` | Recessed Motif frame around `wp-render`'s `fl_draw_image()` RGBA8 buffer |
| Scrollbars / Jump Buttons | `SCROLL_W` | `16 px` | Vertical scrollbar column hosts native FLTK `@-38|>` (Prev Page) and `@-32|>` (Next Page) buttons |
| Application Bar | `STATUS_H` | `24 px` | 4 interactive clickable wells honoring `Preferences::app_bar` visibility flags |

Default Motif surface colors: `MOTIF_BG = (211, 211, 211)`, `MOTIF_WHITE = (255, 255, 255)`, `MOTIF_FG = (0, 0, 0)`. QuickTips use FLTK `Tooltip` styled in WP 8.1 pale yellow (`#FFFFE0`, `Helvetica 11pt`, `0.45 s` delay).

Total window size for the default `850×568` canvas is `870×696` with the Ruler Bar hidden (Phase 3 layout) and `870×720` with `--ruler` enabled.

---

## 2. Clean-Room 40-Icon Motif Pixel-Art Catalog

[`crates/wp-gui/src/icons.rs`](../../crates/wp-gui/src/icons.rs) defines `IconId` with **40 original static ASCII pixel grids** rendered to RGBA8 `RgbImage`s using a classic 1998 16-color VGA/Motif palette — **zero proprietary Corel artwork is referenced or stored**.

- **30 × `16×16` Toolbar & Property Bar icons:**
  - Toolbar (22): `New`, `Open`, `Save`, `Print`, `Cut`, `Copy`, `Paste`, `Undo`, `Redo`, `Find`, `Summary`, `Preferences`, `Table`, `Columns`, `HeaderFooter`, `PageNumber`, `PageView`, `FitPage`, `Ruler`, `RevealCodes`, `MacroPlay`, `MacroRecord`.
  - Property Bar (8): `Bold`, `Italic`, `Underline`, `AlignLeft`, `AlignCenter`, `AlignRight`, `AlignFull`, `FontDialog`.
- **10 × `24×24` Preferences Hub icons:**
  - `PrefDisplay`, `PrefEnvironment`, `PrefFiles`, `PrefSummary`, `PrefFont`, `PrefConvert`, `PrefAppBar`, `PrefKeyboard`, `PrefColors`, `PrefPrint`.
- **Disabled / etched states:** `icon_disabled_rgba()` and `apply_icon()` synthesize classic Motif embossed greyscale `deimage` variants used automatically by FLTK when `Cut`, `Copy`, `Undo`, or `Redo` are deactivated.
- **Geometric controls:** Scrollbar page-jump arrows use built-in FLTK vector label glyphs (`@-38|>` and `@-32|>`) rather than custom bitmaps.
- **Unit verification:** `icons::tests::all_icons_have_exact_dimensions_distinct_hashes_and_disabled_variants` checks exact dimensions, opaque pixel presence, disabled-variant divergence, and 40 distinct SHA-256 digests across `IconId::ALL`.

---

## 3. Property Bar, Ruler Bar & Page Navigation

- **Property Bar:**
  - `ch_font` (`184 px`, widened from `152 px` after visual inspection so `"Times New Roman Regular"` renders without clipping), `ch_size` (`54 px`, presets `8..=72 pt`), `Bold`/`Italic`/`Underline` toggles, `Left`/`Center`/`Right`/`Full` justification toggles, `ch_spacing` (`54 px`, `1.0`–`2.0`), `ch_style` (`112 px`, `Normal`, `Heading 1`–`5`, plus custom document styles), `ch_zoom` (`76 px`, `50%`–`200%` + `Fit Page`), and `btn_font_dlg` (`FontDialog` icon).
  - All `Choice` callbacks check `syncing_chrome: Rc<Cell<bool>>` so programmatic cursor-tracking updates never insert duplicate formatting codes.
  - `AppState::font_and_layout_at_cursor()` / `active_font_info()` keep dropdowns synchronized with the formatting at the caret (e.g., jumping to Page 2 Landscape switches `ch_font` to `Roman-WP` and `ch_size` to `12`).
- **Ruler Bar ([`crates/wp-gui/src/ruler.rs`](../../crates/wp-gui/src/ruler.rs)):**
  - Pure headless geometry helpers: `wpu_to_ruler_x`, `ruler_x_to_snapped_wpu` (snapped to `150 WPU = 1/8"`), and `hit_test_margin_handle` (`±6 px`).
  - Renders white printable track aligned to the active page's paper geometry and margins (scanning mid-page `Token::MarginLeft` / `MarginRight` codes in `active_page_margins_wpu()`), inch/metric ticks honoring `MeasureUnit`, default `0.50"` tab-stop markers, and draggable Left/Right margin triangles emitting `UiAction::SetLeftMarginWpu` / `SetRightMarginWpu` on release.
- **Scrollbar Page Jump Buttons:**
  - `btn_prev_page` (`@-38|>`) and `btn_next_page` (`@-32|>`) sit directly below the vertical scrollbar (`16×16` each) and deactivate at page boundaries (`cur_page == 0` / `cur_page + 1 >= total_pages`).
  - `AppState::go_to_page_index()` calls `clamp_scroll()` before a **single** `re_render()` (removing an earlier redundant double `re_render()` that doubled page-jump latency in debug builds).

---

## 4. Application Bar, QuickMenus & Preferences Hub

- **Interactive 4-well Application Bar (`status_row`):**
  - `status_font` (`220 px`) → opens Font dialog (`F9`).
  - `status_insert` (`74 px`) → toggles Insert/Typeover mode (`Key::Insert`; typeover overwrites only `Token::Char(_)`, never Reveal Codes tokens).
  - `status_mode` (flexible) → toggles Reveal Codes (`Alt+F3`).
  - `status_pos` (`195 px`) → opens Go To dialog (`Ctrl+G`).
  - Dynamically hides/shows wells based on `Preferences::app_bar` (`show_font`, `show_mode`, `show_position`).
- **QuickMenus ([`crates/wp-gui/src/canvas.rs`](../../crates/wp-gui/src/canvas.rs)):**
  - Allocated once inside `DocumentCanvas::new` (avoiding per-click `MenuItem::new` leaks).
  - **Document QuickMenu:** `Cut`, `Copy`, `Paste`, `Select All`, `Font...`, `Margins...`, `Page Size...`, `Insert Table...`, `Find and Replace...`, `Reveal Codes`.
  - **Reveal Codes QuickMenu:** `Delete Forward`, `Delete Backward`, `Select All`, `Hide Reveal Codes`, `Preferences...`.
- **10-Icon Preferences Hub ([`crates/wp-gui/src/dialogs.rs`](../../crates/wp-gui/src/dialogs.rs)):**
  - `540×305` modal window displaying a `5×2` grid of `96×80` raised Motif buttons (`Align::Inside`), each paired with a `24×24` `IconId::Pref*` icon and tooltip (`Display`, `Environment`, `Files`, `Summary`, `Font`, `Convert`, `App Bar`, `Keyboard`, `Colors`, `Print`), plus `Load INI...`, `Save INI...`, `Reset Defaults`, `OK`, and `Cancel` at `y = 256`.
- **Editing what is there:** boxes, headers, footers, notes and watermarks can be opened again for
  editing, and boxes moved and resized with the mouse (see [23](23-native-graphics.md)).
- As in WP, OK in Preferences saves at once. The Macro Editor asks before Close, Escape or Play drops
  changed text. A closed dialog gives the keyboard back to the document.
- **View Bar Toggles & Reset:** `View` menu toggles Toolbar, Property Bar, Ruler Bar (`Alt+Shift+F3`, checked before `Alt+F3`), and Application Bar; `Window -> Reset Layout` (`UiAction::ResetView`) restores `(true, true, false, true)` and `zoom_percent = 100`.

---

## 5. FLTK 1.5.24 Implementation Notes

- `draw::draw_polygon` and `draw::draw_loop` take 6 `i32` coordinates (whereas `draw_polygon3`/`draw_loop3` take 4 `Coord<i32>`).
- `widget_extends!` wrapper `RulerBar` must be dereferenced (`&*ruler_bar`) when passed to `Flex::fixed`.
- `Align::Inside` provides FLTK's default image-over-text centering for labeled icon buttons like the Preferences Hub (`Align::ImageOverText` does not exist in `fltk::enums::Align`).
- For icon-only Toolbar and Property Bar buttons (`make_icon_btn` / `make_icon_toggle`), passing a non-null empty label `""` with default `FL_ALIGN_IMAGE_OVER_TEXT` causes FLTK's `fl_draw()` to reserve a full `fl_height()` text line beneath the image, shifting every `16×16` icon upward onto the button's top bevel. Passing `None` as the label and setting `Align::Center | Align::Inside | Align::ImageBackdrop` routes rendering through `Fl_Widget::draw_backdrop()`, which draws `image()` (or `deimage()` when inactive) at exact integer center `(x + (w - img_w)/2, y + (h - img_h)/2)`.
- On WM-free `Xvfb`, `xdotool key --window <modal_id> Escape` races with modal window destruction on `KeyRelease` (`BadWindow` on `X_SendEvent`); sending `Escape` via focused XTEST (`windowfocus --sync` then `xdotool key Escape`) avoids the race.

---

## 6. Verification Results

- **Workspace unit & integration tests:** `cargo test --workspace` — **74/74 passing, 0 warnings** (`wp-cli` 8, `wp-core` 38 + 7 `wpd_roundtrip`, `wp-gui` 13, `wp-render` 8).
- **Phase 3 `Xvfb` GUI check ([`scripts/test_phase3_gui_xvfb.py`](../../scripts/test_phase3_gui_xvfb.py)):** Verified `0` differing blit pixels (`850×568` crop inside `870×696`), smoke draw parity, `Alt+F3` Reveal Codes toggle, drag selection + `[Select]` marker, and `Ctrl+S` `.wpd` round-trip.
- **Phase 6 `Xvfb` GUI check ([`scripts/test_phase6_gui_xvfb.py`](../../scripts/test_phase6_gui_xvfb.py)):** All **5/5 checks passed** against `tests/fixtures/phase5_m3_export_layout.wpd` (`--ruler`):
  1. Headless dump: `850×568` (`sha256=f8590f60812d76d3...`)
  2. Blit parity & bars: `diff_px=0`, `toolbar_colors=8`, `propbar_white=7566`, `ruler_white=10799`, `ruler_dark=423`, `bevel_dark=(0,0)`
  3. Scrollbar page jump: `p1->p2 diff=61455 px`, `p2->p1 diff=0 px`
  4. `Alt+Shift+F3` Ruler toggle & Preferences Hub: `ruler_toggle_diff=10797 px`, `pref_colors=9`, clean `Escape` dismissal confirmed
  5. Right-click Document QuickMenu & exit: `menu_diff=22990 px`, clean `Ctrl+Q` exit `0`
- **Visual inspection:** `01_main_with_ruler.png`, `01_bars_zoom.png`, `03_ruler_off.png`, `04_prefs_hub.png`, and `05_context_menu.png` inspected directly — `"Times New Roman Regular"` fits cleanly in `ch_font=184px`, all 30 Toolbar & Property Bar icons (22 Toolbar including etched disabled variants + 8 Property Bar) sit centered inside their Motif button bevels, all 10 Preferences Hub `24×24` icons render crisply with no clipping or overlap, and the QuickMenu popup renders cleanly at the pointer.
- **Core/Renderer & CI parity preservation:** `crates/wp-core` and `crates/wp-render` have zero diffs, preserving the existing offline CI bit-exact parity baseline (**58/58 `[MATCH]`** across Linux and Windows in GitHub Actions).
