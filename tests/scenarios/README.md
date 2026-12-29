# Phase 4 Automated Differential Replay Scenarios (`tests/scenarios/`)

Clean-room JSON keystroke scenarios replayed identically in both live WordPerfect 8.1 (`xwp` under Docker `--tmpfs` + host `Xvfb` + `xdotool`) and headless `wp-cli json` via [`scripts/diff_phase4_replay.py`](../../scripts/diff_phase4_replay.py).

## Scenario Format
- `name`: Scenario stem used for output directory `reference/phase4_diff/<name>/`.
- `base_wpd`: Optional repository-relative `.wpd` fixture (`null` starts from an identical freshly saved empty WP 8.1 seed document).
- `capture_reveal_codes`: Whether to toggle `Alt+F3` and capture side-by-side Reveal Codes split views.
- `export_ps_pdf`: Whether to export deterministic `.ps` and `.pdf` files and validate them (including Ghostscript rasterization when installed).
- `steps`: Ordered list of `{"action": "type", "text": "..."}` or `{"action": "key", "key": "..."}` actions.

> Note: Line 0 stays left-justified in all scenarios so pressing `Ctrl+Home` before Page View capture parks WP 8.1's 1 px vertical caret cleanly at `x = 100` (outside the ink-band region `x >= 102`).

## Included Scenarios
1. `01_basic_typing_and_tabs.json` — Typing, breakable hyphen (`0x84`), blank line, and 0.5" tab stops.
2. `02_paired_attributes.json` — Bold, Italic, Underline, and nested Bold+Italic paired Reveal Codes.
3. `03_word_wrap_paragraph.json` — Multi-line soft-wrapped paragraph with inline Bold/Italic spans.
4. `04_cursor_nav_and_editing.json` — Arrows, `Home`/`End`, `Ctrl+Home`/`Ctrl+End`, `BackSpace`, `Delete`, and mid-document insertion.
5. `05_selection_and_special_codes.json` — `Shift+Left` selection + `Ctrl+b`, selection overwrite, `[HSpc]` (`Ctrl+space`), and `[HPg]` (`Ctrl+Return`).
6. `06_edit_fixture_reveal_and_export.json` — Editing `tests/fixtures/minimal_hello.wpd` with `Ctrl+e`/`Ctrl+r`/`Ctrl+l` justification codes, Reveal Codes capture, and PS/PDF export.
