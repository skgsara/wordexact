# wordexact — Agent Instructions

## Mission
`wordexact` is a reverse-engineered, clean-room-style Rust reimplementation of WordPerfect 8.1 for Linux, targeting macOS, Windows, and Linux with **bit-for-bit `.wpd` / PDF parity** and **pixel-exact document canvas rendering**.

## Hard Rules (Never Violate)
1. **No Copyrighted Assets in Git:** Never commit Corel Linux ISOs, `.deb` packages, `xwp` binaries, Corel Type 1 fonts (`.pfb`/`.afm`), or Ghidra project databases (`*.rep`, `*.gpr`). All reference materials live strictly inside `/reference/` (gitignored except `/reference/NOTES.md`).
2. **Strict Core Decoupling:** `crates/wp-core` must have **zero GUI or OS-specific rendering dependencies**. All `.wpd` parsing/serialization, Reveal Codes stream logic, WPU (1200 units/inch) layout math, and PostScript/PDF generation belong here.
3. **Hybrid UI Boundary:** `crates/wp-gui` uses `fltk-rs` for Motif-style window chrome, menus, and dialogs. The document view and Reveal Codes pane MUST be rendered into an RGBA pixel buffer by `crates/wp-render` (using FreeType with fixed hinting flags) and blitted via `fl_draw_image()`.
4. **Verify Before Advancing:** Run `cargo test --workspace` after every code change. Every behavioral quirk or layout rule implemented from reverse engineering must be documented in `docs/re/` and verified against the live WP 8.1 reference binary in `Xvfb` when possible.

## Workspace Layout
- `crates/wp-core`: Headless document model, Reveal Codes token stream, `.wpd` I/O, pagination/WPU math.
- `crates/wp-render`: Type 1 font loader + pure-Rust RGBA software renderer for document & Reveal Codes panes.
- `crates/wp-gui`: `fltk-rs` desktop shell.
- `crates/wp-cli`: Headless CLI & JSON command harness for automated differential testing against real WP 8.1.
- `docs/re/`: Ghidra notes, binary triage logs, and file format specs.
- `scripts/`: Reference extraction and differential test scripts.
- `tests/fixtures/`: Small synthetic `.wpd` test fixtures (whitelisted in `.gitignore`).

## Workflow
- Work through `ROADMAP.md` **one milestone at a time**.
- Do not start a new phase until the current phase's **Gate** check passes.
