# Reverse Engineering Notes (`docs/re/`)

Clean-room documentation index for binary triage, symbol maps, file format notes, and behavioral quirks verified against the live WP 8.1 reference binary.

> **Hard Rule:** Store extracted binaries, ISOs, `.deb` packages, proprietary fonts, and Ghidra project databases (`*.rep`, `*.gpr`) strictly inside `/reference/` (gitignored). Commit only clean-room notes here.

## Planned Files
- `00-triage.md` — Output notes from `file`, `ldd`, `nm`, and `strings` on `xwp` and its shared libraries (Phase 0).
- `01-symbols.md` — Initial function/symbol map produced via headless Ghidra `analyzeHeadless` (Phase 0).
