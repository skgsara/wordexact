#!/usr/bin/env python3
"""The licences of everything a build contains.

  packaging/licenses.py check            THIRD_PARTY_NOTICES.md must match Cargo.lock (CI runs this)
  packaging/licenses.py write            bring the table in THIRD_PARTY_NOTICES.md up to date
  packaging/licenses.py bundle DIR       write the full licence texts for a package into DIR

`cargo metadata` tells which crates are linked into wp-gui and wp-cli on the seven targets; build
scripts and test-only crates are not part of the programs and are left out. The texts come from the
crates' own sources as cargo downloaded them. A crate with a licence that is not on the list
below, or without a licence text, is an error.
"""

from __future__ import annotations

import json
import re
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
NOTICES = ROOT / "THIRD_PARTY_NOTICES.md"
BEGIN, END = "<!-- crates: written by packaging/licenses.py -->", "<!-- end of crates -->"
TARGETS = (
    "x86_64-unknown-linux-gnu", "i686-unknown-linux-gnu", "aarch64-unknown-linux-gnu",
    "armv7-unknown-linux-gnueabihf", "x86_64-pc-windows-msvc", "i686-pc-windows-msvc", "aarch64-pc-windows-msvc",
)
ACCEPTED = {"MIT", "Apache-2.0", "Zlib", "0BSD", "Unlicense", "Unicode-3.0", "BSD-3-Clause", "ISC"}
# Libraries whose C or C++ sources are inside a crate: where their own terms are written.
INSIDE = {
    "fltk-sys": {
        "FLTK": "cfltk/fltk/COPYING",
        "libpng (in FLTK)": "cfltk/fltk/png/LICENSE",
        "zlib (in FLTK)": "cfltk/fltk/zlib/README",
        "libjpeg of the Independent JPEG Group (in FLTK)": "cfltk/fltk/jpeg/README",
        "xutf8 (in FLTK)": "cfltk/fltk/src/xutf8/COPYING",
        "nanosvg (in FLTK)": "cfltk/fltk/nanosvg/nanosvg.h",
        "cfltk": "cfltk/LICENSE",
    },
    "freetype-sys-nopng": {
        "FreeType": "freetype2/docs/FTL.TXT",
        "FreeType, choice of licences": "freetype2/LICENSE.TXT",
    },
}
# Files of this repository a package must carry as they are.
OWN = {
    "LICENSE-MIT": "LICENSE-MIT",
    "LICENSE-APACHE": "LICENSE-APACHE",
    "THIRD_PARTY_NOTICES.md": "THIRD_PARTY_NOTICES.md",
    "scowl/LICENSE.scowl": "crates/wp-core/assets/spell/LICENSE.scowl",
    "tex-gyre/README.md": "crates/wp-render/assets/fonts/tex-gyre/README.md",
    "tex-gyre/GUST-FONT-LICENSE.txt": "crates/wp-render/assets/fonts/tex-gyre/GUST-FONT-LICENSE.txt",
    "tex-gyre/LPPL-1.3c.txt": "crates/wp-render/assets/fonts/tex-gyre/LPPL-1.3c.txt",
}


def linked_crates() -> list[dict]:
    found: dict[str, dict] = {}
    for target in TARGETS:
        meta = json.loads(subprocess.check_output(
            ["cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", target], cwd=ROOT))
        packages = {p["id"]: p for p in meta["packages"]}
        nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
        todo = [p["id"] for p in meta["packages"] if p["name"] in ("wp-gui", "wp-cli")]
        seen = set()
        while todo:
            pid = todo.pop()
            if pid in seen:
                continue
            seen.add(pid)
            pkg = packages[pid]
            # A proc macro runs in the compiler; nothing of it or below it is linked.
            if any("proc-macro" in t["kind"] for t in pkg["targets"]):
                continue
            if pkg["source"]:
                found[pid] = pkg
            todo += [d["pkg"] for d in nodes[pid]["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]
    return sorted(found.values(), key=lambda p: (p["name"], p["version"]))


def texts_of(pkg: dict) -> list[Path]:
    here = Path(pkg["manifest_path"]).parent
    return sorted(p for p in here.iterdir()
                  if p.is_file() and re.match(r"(licen[cs]e|copying|notice|unlicense)", p.name, re.I))


def problems(crates: list[dict]) -> list[str]:
    out = []
    for p in crates:
        names = set(re.findall(r"[A-Za-z0-9.-]+", p["license"] or "")) - {"OR", "AND", "WITH"}
        if not names or names - ACCEPTED:
            out.append(f"{p['name']} {p['version']}: licence {p['license']!r} is not on the accepted list")
        if not texts_of(p):
            out.append(f"{p['name']} {p['version']}: no licence text in its sources")
        here = Path(p["manifest_path"]).parent
        out += [f"{p['name']}: {f} is missing" for f in INSIDE.get(p["name"], {}).values() if not (here / f).is_file()]
    out += [f"{name} is not among the crates any more" for name in INSIDE if name not in {p["name"] for p in crates}]
    out += [f"{f} is missing" for f in OWN.values() if not (ROOT / f).is_file()]
    return out


def table(crates: list[dict]) -> str:
    rows = [f"| {p['name']} | {p['version']} | {p['license']} |" for p in crates]
    return "\n".join([BEGIN, "| Crate | Version | Licence |", "|---|---|---|", *rows, END])


def bundle(crates: list[dict], out: Path) -> None:
    for name, src in OWN.items():
        (out / name).parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(ROOT / src, out / name)
    # Many crates carry the same text; each is printed once with the names it belongs to.
    texts: dict[str, list[str]] = {}
    for p in crates:
        here = Path(p["manifest_path"]).parent
        for f in texts_of(p):
            text = f.read_text(encoding="utf-8", errors="replace").replace("\r\n", "\n").strip()
            texts.setdefault(text, []).append(f"{p['name']} {p['version']} ({f.name})")
        for what, rel in INSIDE.get(p["name"], {}).items():
            text = (here / rel).read_text(encoding="utf-8", errors="replace").replace("\r\n", "\n")
            if rel.endswith(".h"):
                text = text[:text.index("*/") + 2]
            texts.setdefault(text.strip(), []).append(f"{what} ({rel.rsplit('/', 1)[-1]})")
    line = "=" * 78
    parts = ["Licence texts of the software inside wp-gui and wp-cli. THIRD_PARTY_NOTICES.md has the overview.\n"]
    for text, names in texts.items():
        parts.append(f"{line}\n" + "\n".join(names) + f"\n{line}\n\n{text}\n")
    (out / "THIRD_PARTY_LICENSES.txt").write_text("\n".join(parts), encoding="utf-8", newline="\n")
    print(f"{len(crates)} crates, {len(texts)} different texts, {len(OWN)} files of our own in {out}")


def main() -> int:
    what = sys.argv[1] if len(sys.argv) > 1 else ""
    if what not in ("check", "write", "bundle") or (what == "bundle") != (len(sys.argv) == 3):
        sys.exit(__doc__)
    crates = linked_crates()
    bad = problems(crates)
    text = NOTICES.read_text(encoding="utf-8")
    now = re.search(re.escape(BEGIN) + ".*?" + re.escape(END), text, re.S)
    if not now:
        bad.append("THIRD_PARTY_NOTICES.md has lost the marks around its table of crates")
    elif what == "write":
        NOTICES.write_text(text.replace(now[0], table(crates)), encoding="utf-8", newline="\n")
    elif now[0] != table(crates):
        bad.append("THIRD_PARTY_NOTICES.md does not match Cargo.lock; run  packaging/licenses.py write")
    for b in bad:
        print(f"ERROR: {b}", file=sys.stderr)
    if bad:
        return 1
    if what == "bundle":
        bundle(crates, Path(sys.argv[2]))
    else:
        print(f"licences: {len(crates)} crates in the programs, all with accepted terms and a text")
    return 0


if __name__ == "__main__":
    sys.exit(main())
