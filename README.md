# wordexact

Clean-room-style Rust reimplementation of **WordPerfect 8.1 for Linux**, targeting **bit-for-bit `.wpd` / PDF parity** and **pixel-exact document canvas rendering** across macOS, Windows, and Linux.

Uses a **Hybrid UI architecture**: `fltk-rs` provides the classic Motif-style window chrome, menus, and dialogs, while `wp-render` renders the document page and Reveal Codes split pane into a pure-Rust RGBA pixel buffer blitted via `fl_draw_image()`.

## Workspace Crates

| Crate | Role | Rendering / GUI Deps |
| --- | --- | --- |
| [`crates/wp-core`](crates/wp-core) | Headless document model, Reveal Codes token stream, WPU (1200 units/inch) geometry, `.wpd` binary I/O | **None** (`serde`, `thiserror` only) |
| [`crates/wp-render`](crates/wp-render) | FreeType Type 1 (`.pfb`/`.afm`) font loader and pure-Rust RGBA8 software renderer + PNG export | FreeType, `png` (no OS GUI) |
| [`crates/wp-gui`](crates/wp-gui) | `fltk-rs` Motif-style desktop shell (`Scheme::Base`) blitting `wp-render`'s framebuffer | `fltk` |
| [`crates/wp-cli`](crates/wp-cli) | Headless CLI (`info`, `render`) and JSON line-protocol harness (`json`) for differential testing | `clap`, `serde_json` |

## Quick Start

```bash
cargo build --workspace
cargo test --workspace

# Inspect engine metadata (or add --wpd <file.wpd> to parse a prefix header)
cargo run -p wp-cli -- info

# Render a document + Reveal Codes pane headlessly to PNG
cargo run -p wp-cli -- render --out /tmp/preview.png --text "Hello WordPerfect 8.1" --reveal-codes
```

## Reference Lab & Live WP 8.1 Oracle

All copyrighted reference assets live strictly inside `/reference/` (gitignored except [reference/NOTES.md](reference/NOTES.md)). Clean-room analysis notes live in [docs/re/](docs/re/README.md).

```bash
# 1. Download/extract Corel Linux 1.2 WP 8.1 + fonts into reference/wp81/
./scripts/setup_reference.sh

# 2. Launch native 32-bit WP 8.1 in Docker (--tmpfs) against host Xvfb
./scripts/run_wp81_xvfb.sh --screenshot reference/wp81_shot.png [optional.wpd]
```

See [reference/NOTES.md](reference/NOTES.md) for required runtime `.deb`s, the `overlayfs` + `libc5` `getcwd()` `--tmpfs` workaround, and Ghidra 12.1.4 headless analysis commands.

## Roadmap Status

See [ROADMAP.md](ROADMAP.md) for full milestones and phase gates.

- **Phase 0 — Reference Lab & Binary Triage:** Complete (`docs/re/00-triage.md`, `docs/re/01-symbols.md`, live Docker + `Xvfb` oracle verified with `.wpd` open/save round-trip).
- **Phase 1 — Minimal `.wpd` & Reveal Codes Engine (`wp-core`):** Next.

## Hard Clean-Room Rules

- **Never commit** Corel Linux ISOs, `.deb` packages, `xwp` binaries, Corel Type 1 fonts (`.pfb`/`.afm`), Ghidra project databases (`*.rep`, `*.gpr`), or non-fixture `.wpd` files.
- Only small synthetic clean-room `.wpd` fixtures are allowed in [tests/fixtures/](tests/fixtures/README.md).
- Keep `crates/wp-core` strictly free of GUI and OS-specific rendering dependencies.
- Run `cargo test --workspace` after every code change. See [AGENTS.md](AGENTS.md) for full agent instructions.
