# Reverse Engineering Notes (`docs/re/`)

Clean-room documentation index for binary triage, symbol maps, file format notes, and behavioral quirks verified against the live WP 8.1 reference binary.

> **Hard Rule:** Store extracted binaries, ISOs, `.deb` packages, proprietary fonts, and Ghidra project databases (`*.rep`, `*.gpr`) strictly inside `/reference/` (gitignored). Commit only clean-room notes here.

## Completed (Phase 0)
- [00-triage.md](00-triage.md) — Binary triage of `xwp` (7.8 MB ELF32 i386, `libc5`, statically linked X11/Motif), companion `wpbin/`/`shbin10/` tools, SCCS source idents, `.wpd` prefix header table, font/driver inventory, and verified Docker `--tmpfs` + host `Xvfb` oracle setup.
- [01-symbols.md](01-symbols.md) — Headless Ghidra 12.1.4 symbol map of `xwp` (25,887 functions, 23 entry points, 209 `<EXTERNAL>` imported symbols, memory blocks, domain keyword groups, and top 50 largest functions).

## Planned (Phase 1+)
- `02-wpd-format.md` — `.wpd` prefix header, index packets, and document-area token stream specification (cross-referencing `libwpd`, Ghidra, and live WP 8.1 saves).
- `03-font-metrics-layout.md` — Corel Type 1 font metrics, FreeType rasterization flags, WPU line-breaking, and word-wrap rules verified against WP 8.1 screenshots.
