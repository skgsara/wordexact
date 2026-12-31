#!/usr/bin/env python3
"""Glyph bitmaps of WordPerfect 8.1 as the reference for wordexact's rasterizer.

WP prints text as Type 3 bitmap fonts at 300 dpi, made by the same rasterizer it
uses on screen (docs/re/29-glyph-rasterizer.md). This script

  faces    lists the Type 1 faces installed for WP (name, key, font file);
  collect  writes a chart document per face (every size, the characters 33-126),
           has WP print it (scripts/wp_print_reference.py) and stores the bitmaps
           under the gitignored `reference/glyphs/<key>/<size>.json`;
  compare  rasterizes the same glyphs with `wp-cli glyph-dump` and prints how many
           are equal, per face and size;
  show     draws WP's and wordexact's bitmap of one glyph side by side.

A stored glyph is {"w", "h": bitmap size in pixels, "left": column of the first
bitmap column relative to the origin, "top": rows from the top of the bitmap down
to the baseline, "rows": hex rows, "adv": advance in WPU}. Two bitmaps are equal
when the same pixels are set relative to the origin.

The bitmaps are made from Corel's and Bitstream's fonts: they are never committed.

  python3 scripts/glyph_reference.py collect --faces base
  python3 scripts/glyph_reference.py compare --faces base
  python3 scripts/glyph_reference.py collect --faces all --sizes 3.5,6,8.4
"""
from __future__ import annotations

import argparse
import json
import re
import subprocess
import sys
import tempfile
from pathlib import Path

import wp_print_reference as wpr

REPO_ROOT = Path(__file__).resolve().parent.parent
REF = REPO_ROOT / "reference"
FONT_DIR = REF / "sysroot/usr/X11R6/lib/X11/fonts/Type1"
GLYPHS = REF / "glyphs"
# The five faces and six sizes of note 29, section 0 (12, 14, 16, 25, 33, 50 pixels per em).
BASE_FACES = ("wpro____", "wphv____", "wpco____", "hum521c", "arrusn")
BASE_SIZES = "3,3.5,4,6,8,12"
CODES = list(range(33, 127))


def ppem_of(size_50pt: int, dpi: int = 300) -> int:
    return (size_50pt * dpi + 600) // 3600


def faces() -> dict[str, dict]:
    """Installed faces by key (the lower-case file stem), one per PostScript font name."""
    if not FONT_DIR.is_dir():
        sys.exit("reference/sysroot is missing: run scripts/setup_reference.sh")
    by_stem: dict[str, dict[str, Path]] = {}
    for p in sorted(FONT_DIR.iterdir()):
        ext = p.suffix.lower()
        if ext in (".pfb", ".afm"):
            slot = by_stem.setdefault(p.stem.lower(), {})
            if ext not in slot or p.name == p.name.lower():
                slot[ext] = p
    out: dict[str, dict] = {}
    seen: set[str] = set()
    # Names with letters first: Corel ships some faces twice, under a number as well.
    for stem in sorted(by_stem, key=lambda s: (s[:1].isdigit(), s)):
        slot = by_stem[stem]
        if ".pfb" not in slot or ".afm" not in slot:
            continue
        head = slot[".afm"].read_bytes()[:4000].decode("latin-1")
        get = lambda k: (re.search(rf"^{k} (.*)$", head, re.M) or ["", ""])[1].strip()
        if not get("FontName") or get("FontName") in seen:
            continue
        seen.add(get("FontName"))
        out[stem] = {"key": stem, "font_name": get("FontName"), "full_name": get("FullName"),
                     "family": get("FamilyName"), "weight": get("Weight"),
                     "italic": get("ItalicAngle") not in ("0", "0.0", "0.00", ""), "pfb": str(slot[".pfb"])}
    return out


def pick_faces(spec: list[str]) -> list[dict]:
    all_faces = faces()
    if spec == ["all"]:
        return list(all_faces.values())
    keys = list(BASE_FACES) if spec == ["base"] else spec
    out = []
    for k in keys:
        hit = all_faces.get(k.lower()) or next(
            (f for f in all_faces.values() if k.lower() in (f["full_name"].lower(), f["font_name"].lower())), None)
        if not hit:
            sys.exit(f"no installed face '{k}' (see: glyph_reference.py faces)")
        out.append(hit)
    return out


def sizes_of(text: str) -> list[int]:
    return [round(float(s) * 50) for s in text.split(",") if s]


# -------------------------------------------------------------------- collect


def chart(face: dict, sizes: list[int], cli: Path, dest: Path) -> None:
    """A document in the face: for every size the characters 33-126 on two lines."""
    chars = "".join(chr(c) for c in CODES)
    cmds = []
    for s in sizes:
        cmds.append({"cmd": "insert_font_face", "family": face["full_name"], "size_pt": s / 50})
        for part in (chars[:47], chars[47:]):
            cmds.append({"cmd": "type_text", "text": part})
            cmds.append({"cmd": "press_key", "key": "Return"})
    cmds.append({"cmd": "save_wpd", "path": str(dest)})
    script = "\n".join(json.dumps(c) for c in cmds) + "\n"
    r = subprocess.run([str(cli), "json"], input=script, capture_output=True, text=True)
    if r.returncode != 0 or not dest.is_file():
        sys.exit(f"wp-cli json failed for {face['key']}: {r.stderr[-400:]}")


def squeeze(name: str) -> str:
    return re.sub(r"[^A-Za-z0-9]", "", name).lower()


def collect(args) -> int:
    todo = pick_faces(args.faces)
    sizes = sizes_of(args.sizes)
    if not args.force:
        todo = [f for f in todo if not all((GLYPHS / f["key"] / f"{s}.json").is_file() for s in sizes)]
    print(f"collect: {len(todo)} faces x {len(sizes)} sizes to print", flush=True)
    cli = args.wp_cli.resolve()
    bad = 0
    for start in range(0, len(todo), args.batch):
        group = todo[start:start + args.batch]
        with tempfile.TemporaryDirectory(prefix="glyph_ref_") as tmp:
            docs = []
            for f in group:
                d = Path(tmp) / f"{f['key']}.wpd"
                chart(f, sizes, cli, d)
                docs.append(d)
            got = wpr.print_files(docs, Path(tmp) / "ps", timeout=120, name=args.container)
            for f, d in zip(group, docs):
                ps = got[d]
                if ps is None:
                    print(f"collect: {f['key']}: WP printed nothing", flush=True)
                    bad += 1
                    continue
                info = wpr.parse_ps(ps.read_bytes())
                # One Type 3 font per size; the text runs say which.
                by_size: dict[int, str] = {}
                for page in info["page_list"]:
                    for r in page["runs"]:
                        by_size.setdefault(r["size"], r["font"])
                want = squeeze(f["full_name"])
                for s in sizes:
                    font = by_size.get(s // 3) or by_size.get((s + 1) // 3) or by_size.get((s + 2) // 3)
                    used = squeeze(re.sub(r"\d{4}$", "", font or ""))
                    # WP adds "Regular" to some names; another face means WP did not know the name.
                    if not font or used not in (want, want + "regular"):
                        print(f"collect: {f['key']} {s / 50:g} pt: WP used '{font}', wanted '{f['full_name']}'", flush=True)
                        bad += 1
                        continue
                    glyphs = info["fonts"][font]["glyphs"]
                    out = {"key": f["key"], "full_name": f["full_name"], "font_name": f["font_name"],
                           "wp_font": font, "size_50pt": s, "dpi": 300, "ppem": ppem_of(s),
                           "glyphs": {str(c): glyphs[c] for c in CODES if c in glyphs}}
                    dest = GLYPHS / f["key"] / f"{s}.json"
                    dest.parent.mkdir(parents=True, exist_ok=True)
                    dest.write_text(json.dumps(out))
        print(f"collect: {min(start + args.batch, len(todo))}/{len(todo)}", flush=True)
    return 1 if bad else 0


# -------------------------------------------------------------------- compare


def ink(g: dict) -> frozenset:
    """Set pixels as (column, row) relative to the origin; row 0 is the first above the baseline."""
    pts = set()
    for r, row in enumerate(g["rows"]):
        bits = int(row, 16) if row else 0
        n = len(row) * 4
        for c in range(g["w"]):
            if bits >> (n - 1 - c) & 1:
                pts.add((g["left"] + c, g["top"] - 1 - r))
    return frozenset(pts)


EXTRA_ARGS: list[str] = []


def ours(cli: Path, face: dict, size: int, slanted: bool = False) -> dict:
    cmd = [str(cli), "glyph-dump", "--pfb", face["pfb"], "--size-50pt", str(size),
           "--codes", f"{CODES[0]}-{CODES[-1]}"] + (["--slanted"] if slanted else []) + EXTRA_ARGS
    r = subprocess.run(cmd, capture_output=True, text=True)
    if r.returncode != 0:
        return {"glyphs": {}, "error": r.stderr.strip()[-200:]}
    return json.loads(r.stdout)


def stored(spec: list[str], sizes: list[int] | None) -> list[tuple[dict, list[int]]]:
    out = []
    for f in pick_faces(spec):
        have = sorted(int(p.stem) for p in (GLYPHS / f["key"]).glob("*.json"))
        have = [s for s in have if sizes is None or s in sizes]
        if have:
            out.append((f, have))
    return out


def compare(args) -> int:
    cli = args.wp_cli.resolve()
    sets = stored(args.faces, sizes_of(args.sizes) if args.sizes else None)
    if not sets:
        sys.exit("nothing stored for these faces: run collect first")
    all_sizes = sorted({s for _, ss in sets for s in ss})
    print(f"{'face':34}" + "".join(f"{ppem_of(s):>4}px/{s / 50:<4g}" for s in all_sizes) + "   total")
    total = [0, 0]
    faces_equal = 0
    per_size = {s: [0, 0] for s in all_sizes}
    misses = []
    for f, sizes in sets:
        cells, row = [], [0, 0]
        for s in all_sizes:
            if s not in sizes:
                cells.append(f"{'-':>10}")
                continue
            ref = json.loads((GLYPHS / f["key"] / f"{s}.json").read_text())["glyphs"]
            got = ours(cli, f, s)["glyphs"]
            same = 0
            for code, g in ref.items():
                if code in got and ink(g) == ink(got[code]):
                    same += 1
                else:
                    misses.append((f["key"], s, int(code)))
            cells.append(f"{same:>5}/{len(ref):<4}")
            for acc in (row, total, per_size[s]):
                acc[0] += same
                acc[1] += len(ref)
        faces_equal += row[0] == row[1]
        if not args.quiet or row[0] != row[1]:
            print(f"{f['full_name'][:33]:34}" + "".join(cells) + f"   {row[0]}/{row[1]}", flush=True)
    print(f"{'all':34}" + "".join(f"{per_size[s][0]:>5}/{per_size[s][1]:<4}" for s in all_sizes)
          + f"   {total[0]}/{total[1]}")
    print(f"equal: {total[0]} of {total[1]} glyphs ({100 * total[0] / max(total[1], 1):.2f} %), "
          f"{faces_equal} of {len(sets)} faces complete")
    if args.misses:
        args.misses.write_text(json.dumps(misses))
    for key, s, code in misses[:args.show]:
        print(f"  differs: {key} {s / 50:g} pt code {code} ({chr(code)!r})")
    return 0 if total[0] == total[1] else 1


def show(args) -> int:
    f = pick_faces([args.face])[0]
    s = sizes_of(args.size)[0]
    ref = json.loads((GLYPHS / f["key"] / f"{s}.json").read_text())["glyphs"]
    got = ours(args.wp_cli.resolve(), f, s)["glyphs"]
    for code in args.codes:
        a, b = ink(ref[str(code)]), ink(got.get(str(code), {"rows": [], "w": 0, "left": 0, "top": 0}))
        pts = a | b
        if not pts:
            continue
        x0, x1 = min(p[0] for p in pts), max(p[0] for p in pts)
        y0, y1 = min(p[1] for p in pts), max(p[1] for p in pts)
        print(f"{f['key']} {s / 50:g} pt ({ppem_of(s)} px) code {code} {chr(code)!r}: "
              f"WP only 'W', wordexact only 'o', both '#'; columns {x0}..{x1}, rows {y1}..{y0}")
        for y in range(y1, y0 - 1, -1):
            line = "".join("#" if (x, y) in a and (x, y) in b else "W" if (x, y) in a else
                           "o" if (x, y) in b else "." for x in range(x0, x1 + 1))
            print(f"  {y:4d} {line}")
    return 0


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--wp-cli", type=Path, default=REPO_ROOT / "target/debug/wp-cli")
    sub = ap.add_subparsers(dest="step", required=True)
    sub.add_parser("faces")
    c = sub.add_parser("collect")
    c.add_argument("--faces", nargs="+", default=["base"], help="'base', 'all', or keys / names")
    c.add_argument("--sizes", default=BASE_SIZES, help="point sizes, comma separated")
    c.add_argument("--batch", type=int, default=20, help="faces per WP run")
    c.add_argument("--force", action="store_true", help="print again what is stored")
    c.add_argument("--container", help="name of the Docker container")
    m = sub.add_parser("compare")
    m.add_argument("--faces", nargs="+", default=["base"])
    m.add_argument("--sizes", help="only these point sizes")
    m.add_argument("--show", type=int, default=0, help="list this many differing glyphs")
    m.add_argument("--quiet", action="store_true", help="only faces with differences")
    m.add_argument("--misses", type=Path, help="write the differing (face, size, code) as JSON")
    m.add_argument("--no-cleanup", action="store_true", help="rasterize without the clean-up of small sizes")
    s = sub.add_parser("show")
    s.add_argument("face")
    s.add_argument("size")
    s.add_argument("codes", nargs="+", type=int)
    args = ap.parse_args()
    if getattr(args, "no_cleanup", False):
        EXTRA_ARGS.append("--no-cleanup")
    if args.step == "faces":
        for f in faces().values():
            print(f"{f['key']:12} {f['full_name']:44} {f['font_name']}")
        return 0
    return {"collect": collect, "compare": compare, "show": show}[args.step](args)


if __name__ == "__main__":
    sys.exit(main())
