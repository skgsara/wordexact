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

With `--free` the faces are the freely licensed fonts bundled in
`crates/wp-render/assets/fonts/` instead of the installed ones: `free-setup`
makes a private copy of WP's font directory and of `shlib10` under the
gitignored `reference/free_fonts/`, adds the bundled fonts and lets WP's own
`wpfi` write the font list (`wp.drs`) for them; `collect --free` prints the
charts with that copy; `export` writes WP's bitmaps of the free fonts as text
to `crates/wp-render/tests/data/` (bitmaps of free fonts may be committed,
bitmaps of Corel's fonts may not).

  python3 scripts/glyph_reference.py free-setup
  python3 scripts/glyph_reference.py collect --free --sizes 3,3.5,4,6,8,8.4,12
  python3 scripts/glyph_reference.py compare --free
  python3 scripts/glyph_reference.py export
  python3 scripts/glyph_reference.py collect --faces base
  python3 scripts/glyph_reference.py compare --faces base
  python3 scripts/glyph_reference.py collect --faces all --sizes 3.5,6,8.4
"""
from __future__ import annotations

import argparse
import os
import shutil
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
# Installed faces that WP lists under another name than the full name of their metrics file
# (family, then width, then weight): found by asking for the rearranged name and checking the
# font WP printed with (docs/re/29-glyph-rasterizer.md, section 11.4).
WP_NAMES = {
    "0374a___": "Swiss 721 Extended Black",
    "brhrdbc": "Bernhard Condensed Bold",
    "coopbla": "Bitstream Cooper Headline Black",
    "du801sbi": "Dutch 801 Semi- Bold Italic",
    "fenicen": "ITC Fenice",
    "futurabc": "Futura Condensed Bold",
    "futuramc": "Futura Condensed Medium",
    "geo703bc": "Geometric Slabserif 703 Condensed Bold",
    "geo703mc": "Geometric Slabserif 703 Condensed Medium",
    "hum521bc": "Humanist 521 Condensed Bold",
    "korinabi": "ITC Korinna Bold Kursiv",
    "korinan": "ITC Korinna",
    "lithogrl": "Lithograph Light",
    "wpcp____": "Cooper-WP Black",
    "zurchbc": "Zurich Condensed Bold",
    "zurchbci": "Zurich Condensed Bold Italic",
}
# The free fonts: bundled files, and the lab copy of WP's font directories that knows them.
FREE_DIR = REPO_ROOT / "crates/wp-render/assets/fonts/tex-gyre"
FREE_LAB = REF / "free_fonts"
FREE_GLYPHS = REF / "glyphs_free"
FREE_SIZES = "3,3.5,4,6,8,8.4,12"
FREE_DATA = REPO_ROOT / "crates/wp-render/tests/data/wp_glyphs_texgyre.txt"
# `wpfi` lists a face under its family name with the weight words after it; these are the
# names it wrote into wp.drs for the bundled fonts (FullName "TeXGyreTermes-Regular" became
# "TeXGyreTermes-", "TeXGyreTermes-BoldItalic" became "TeXGyreTermes- Bold Italic").
FREE_STYLE = {"Regular": "", "Bold": " Bold", "Italic": " Italic", "BoldItalic": " Bold Italic"}
FREE = False
FREE_VARIANT_DATA = REPO_ROOT / "crates/wp-render/tests/data/wp_glyphs_texgyre_variants.txt"
# Variants of bundled faces for what the faces themselves do not show. Each is a copy under a
# family name of its own (so that WP has no bold or italic face for it), with text put into its
# Private dictionary; `attr` is the key pressed before the chart is typed.
#   key: (source, family, text for Private, key, options of the `face` line of the export)
VARIANTS = {
    "qhvr-family": ("qhvr", "WXFamBlues", b"/FamilyBlues[-20 0 518 538 693 716 735 755]def\n", None,
                    "family-blues=-20,0,518,538,693,716,735,755"),
    "qhvr-lang1": ("qhvr", "WXLangOne", b"/LanguageGroup 1 def\n", None, "language-group=1"),
    "qtmr-slant": ("qtmr", "WXPlainT", b"", "ctrl+i", "slanted"),
    "qcrr-slant": ("qcrr", "WXPlainC", b"", "ctrl+i", "slanted"),
    "qtmr-bold": ("qtmr", "WXPlainT", b"", "ctrl+b", "bold-attribute"),
}


def _crypt(data: bytes, r: int, decrypt: bool) -> bytes:
    out = bytearray()
    for c in data:
        v = c ^ (r >> 8)
        out.append(v)
        r = (((c if decrypt else v) + r) * 52845 + 22719) & 0xFFFF
    return bytes(out)


def make_variant(stem: str, family: str, private_text: bytes, dest_dir: Path) -> Path:
    """Write `<family>.pfb` and `.afm`: the bundled face `stem` renamed, with more Private entries."""
    import gzip
    data = (FREE_DIR / f"{stem}.pfb").read_bytes()
    segs, i = [], 0
    while i < len(data) and data[i] == 0x80 and data[i + 1] != 3:
        n = int.from_bytes(data[i + 2:i + 6], "little")
        segs.append((data[i + 1], data[i + 6:i + 6 + n]))
        i += 6 + n
    head, body, tail = segs[0][1], b"".join(s for t, s in segs if t == 2), segs[-1][1]
    old = re.search(rb"/FamilyName\((\w+)\)", head).group(1)
    head = head.replace(old, family.encode())
    plain = _crypt(body, 55665, True)[4:]
    m = re.match(rb"dup/Private (\d+) dict", plain)
    plain = plain.replace(m.group(0), b"dup/Private %d dict" % (int(m.group(1)) + 4), 1)
    plain = plain.replace(b"/BlueScale", private_text + b"/BlueScale", 1)
    body = _crypt(bytes(4) + plain, 55665, False)
    seg = lambda t, b: bytes([0x80, t]) + len(b).to_bytes(4, "little") + b
    pfb = dest_dir / f"{family.lower()}.pfb"
    pfb.write_bytes(seg(1, head) + seg(2, body) + seg(1, tail) + b"\x80\x03")
    afm = gzip.decompress((FREE_DIR / f"{stem}.afm.gz").read_bytes()).replace(old, family.encode())
    (dest_dir / f"{family.lower()}.afm").write_bytes(afm)
    return pfb


def glyph_dir() -> Path:
    return FREE_GLYPHS if FREE else GLYPHS


def free_faces() -> dict[str, dict]:
    """The bundled free faces by file stem."""
    import gzip
    out: dict[str, dict] = {}
    for pfb in sorted(FREE_DIR.glob("*.pfb")):
        head = gzip.decompress((FREE_DIR / f"{pfb.stem}.afm.gz").read_bytes())[:4000].decode("latin-1")
        get = lambda k: (re.search(rf"^{k} (.*)$", head, re.M) or ["", ""])[1].strip()
        family, _, style = get("FullName").partition("-")
        out[pfb.stem] = {"key": pfb.stem, "font_name": get("FontName"), "full_name": get("FullName"),
                         "wp_name": f"{family}-{FREE_STYLE[style]}", "family": get("FamilyName"),
                         "weight": get("Weight"), "italic": "Italic" in style, "pfb": str(pfb)}
    for key, (stem, family, _, attr, options) in VARIANTS.items():
        base = out[stem]
        old = base["family"]
        out[key] = dict(base, key=key, font_name=base["font_name"].replace(old, family),
                        full_name=base["full_name"].replace(old, family), wp_name=f"{family}-",
                        pfb=str(FREE_LAB / "type1" / f"{family.lower()}.pfb"), attr=attr,
                        slanted=options == "slanted", options=options, variant=True)
    return out


def free_setup(args) -> int:
    """A copy of WP's Type 1 directory and of shlib10 that also hold the bundled free fonts."""
    import gzip
    s = REF.resolve() / "sysroot"
    if not s.is_dir():
        s = (REF / "sysroot").resolve()
    src_t1 = s / "usr/X11R6/lib/X11/fonts/Type1"
    src_lib = s / "usr/lib/wp8/shlib10"
    if not src_t1.is_dir() or not (s / "usr/lib/wp8/shbin10/wpfi").is_file():
        sys.exit("reference/sysroot is missing: run scripts/setup_reference.sh")
    lab = FREE_LAB.resolve()
    t1, lib = lab / "type1", lab / "shlib10"
    if (lib / "wp.drs").is_file() and not args.force:
        print(f"free-setup: {lib / 'wp.drs'} exists (use --force to make it again)")
        return 0
    lab.mkdir(parents=True, exist_ok=True)
    for d in (t1, lib):
        shutil.rmtree(d, ignore_errors=True)
    shutil.copytree(src_t1, t1)
    shutil.copytree(src_lib, lib)
    (lib / "wp.drs").unlink(missing_ok=True)
    for pfb in sorted(FREE_DIR.glob("*.pfb")):
        shutil.copyfile(pfb, t1 / pfb.name)
        (t1 / f"{pfb.stem}.afm").write_bytes(gzip.decompress((FREE_DIR / f"{pfb.stem}.afm.gz").read_bytes()))
    for stem, family, text, _, _ in VARIANTS.values():
        make_variant(stem, family, text, t1)
    for name in ("fonts.dir", "fonts.scale"):
        (t1 / name).unlink(missing_ok=True)
    subprocess.run("mkfontscale && mkfontdir", shell=True, cwd=t1, check=True)
    name = args.container or f"wordexact_wpfi_{os.getpid()}"
    cmd = ["docker", "run", "--rm", "--name", name, "--user", f"{os.getuid()}:{os.getgid()}",
           "-v", f"{s}/lib/ld-linux.so.1.9.11:/lib/ld-linux.so.1:ro",
           "-v", f"{s}/usr/lib/wp8:/usr/lib/wp8:ro",
           "-v", f"{lib}:{wpr.SHLIB_INSIDE}",
           "-v", f"{s}/usr/lib/libc5-compat:/usr/lib/libc5-compat:ro",
           "-v", f"{s}/usr/X11R6:/usr/X11R6:ro",
           "-v", f"{t1}:{wpr.TYPE1_INSIDE}:ro",
           "--tmpfs", "/work:rw,mode=1777", "--tmpfs", "/home/wp:rw,mode=1777", "-w", "/work",
           "-e", "HOME=/home/wp", "-e", "LANG=C", "-e", "LC_ALL=C",
           "-e", "PATH=/usr/lib/wp8/wpbin:/usr/lib/wp8/shbin10:/usr/bin:/bin",
           "-e", "LD_LIBRARY_PATH=/usr/lib/wp8/wpbin:/usr/lib/wp8/shlib10:/usr/lib/libc5-compat:/lib:/usr/lib",
           wpr.DOCKER_IMAGE, "/usr/lib/wp8/shbin10/wpfi"]
    subprocess.run(cmd, capture_output=True)
    drs = lib / "wp.drs"
    if not drs.is_file():
        sys.exit("free-setup: wpfi wrote no wp.drs")
    text = drs.read_bytes()
    known = [f["key"] for f in free_faces().values() if Path(f["pfb"]).name.encode() in text]
    print(f"free-setup: wp.drs lists {len(known)} of {len(free_faces())} bundled faces: {' '.join(known)}")
    return 0 if len(known) == len(free_faces()) else 1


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
        if stem in WP_NAMES:
            out[stem]["wp_name"] = WP_NAMES[stem]
    return out


def pick_faces(spec: list[str]) -> list[dict]:
    all_faces = free_faces() if FREE else faces()
    if FREE and spec == ["base"]:
        spec = ["all"]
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
        cmds.append({"cmd": "insert_font_face", "family": face.get("wp_name", face["full_name"]), "size_pt": s / 50})
        attr = [{"cmd": "press_key", "key": face["attr"]}] if face.get("attr") else []
        cmds += attr
        for part in (chars[:47], chars[47:]):
            cmds.append({"cmd": "type_text", "text": part})
            cmds.append({"cmd": "press_key", "key": "Return"})
        cmds += attr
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
        todo = [f for f in todo if not all((glyph_dir() / f["key"] / f"{s}.json").is_file() for s in sizes)]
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
            lab = {}
            if FREE:
                if not (FREE_LAB / "shlib10/wp.drs").is_file():
                    sys.exit("no font list for the free fonts: run  glyph_reference.py free-setup  first")
                lab = {"type1_dir": FREE_LAB / "type1", "shlib_dir": FREE_LAB / "shlib10"}
            got = wpr.print_files(docs, Path(tmp) / "ps", timeout=120, name=args.container, **lab)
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
                want = squeeze(f.get("wp_name", f["full_name"]))
                for s in sizes:
                    font = by_size.get(s // 3) or by_size.get((s + 1) // 3) or by_size.get((s + 2) // 3)
                    used = squeeze(re.sub(r"\d{4}$", "", font or ""))
                    # WP adds "Regular" to some names; another face means WP did not know the name.
                    if not font or used not in (want, want + "regular"):
                        print(f"collect: {f['key']} {s / 50:g} pt: WP used '{font}', wanted '{f.get('wp_name', f['full_name'])}'", flush=True)
                        bad += 1
                        continue
                    glyphs = info["fonts"][font]["glyphs"]
                    out = {"key": f["key"], "full_name": f["full_name"], "font_name": f["font_name"],
                           "wp_font": font, "size_50pt": s, "dpi": 300, "ppem": ppem_of(s),
                           "glyphs": {str(c): glyphs[c] for c in CODES if c in glyphs}}
                    dest = glyph_dir() / f["key"] / f"{s}.json"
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
        have = sorted(int(p.stem) for p in (glyph_dir() / f["key"]).glob("*.json"))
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
            ref = json.loads((glyph_dir() / f["key"] / f"{s}.json").read_text())["glyphs"]
            got = ours(cli, f, s, f.get("slanted", False))["glyphs"]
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
    ref = json.loads((glyph_dir() / f["key"] / f"{s}.json").read_text())["glyphs"]
    got = ours(args.wp_cli.resolve(), f, s, f.get("slanted", False))["glyphs"]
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


def export(args) -> int:
    """WP's bitmaps of the free fonts as text: one line per glyph.

    `face <file stem> <WP's font name>` starts a face, `size <1/50 pt> <pixels per em>` a size,
    and a glyph is `<code> <left> <top> <width> <height> <rows>`: left and top place the bitmap
    relative to the origin (top = rows above the baseline), rows are hexadecimal, top row first,
    separated by `/`, each padded to whole bytes as WP's PostScript has them.
    """
    global FREE
    FREE = True
    sets = stored(["all"], None)
    if not sets:
        sys.exit("nothing stored: run  free-setup  and  collect --free  first")
    cli = args.wp_cli.resolve()
    for variants, dest in ((False, args.out), (True, args.variants_out)):
        lines = ["# Glyph bitmaps that WordPerfect 8.1 for Linux made from the TeX Gyre fonts bundled in",
                 "# crates/wp-render/assets/fonts/tex-gyre (GUST Font License), taken from its PostScript",
                 "# output at 300 dpi. Written by scripts/glyph_reference.py export; format in its help.",
                 "# No font of Corel or Bitstream was used for any line of this file."]
        if variants:
            lines += ["# These faces are the bundled ones under another family name, changed as the words",
                      "# after the font name say: more entries in the Private dictionary, or printed with",
                      "# the italic attribute where the family has no italic face (slanted by WP).",
                      "# A line `differs <size> <codes>` lists the glyphs wordexact is known to draw differently."]
        count = 0
        for f, sizes in sets:
            if bool(f.get("variant")) != variants:
                continue
            source = VARIANTS[f["key"]][0] if variants else f["key"]
            lines.append(f"face {source} {f['full_name']}" + (f" {f['options']}" if f.get("options") else ""))
            for s in sizes:
                data = json.loads((glyph_dir() / f["key"] / f"{s}.json").read_text())
                lines.append(f"size {s} {data['ppem']}")
                got = ours(cli, f, s, f.get("slanted", False))["glyphs"] if variants else {}
                differs = []
                for code in CODES:
                    g = data["glyphs"].get(str(code))
                    if g is None:
                        continue
                    lines.append(f"{code} {g['left']} {g['top']} {g['w']} {len(g['rows'])} {'/'.join(g['rows'])}")
                    count += 1
                    if variants and (str(code) not in got or ink(g) != ink(got[str(code)])):
                        differs.append(str(code))
                if differs:
                    lines.append(f"differs {s} {','.join(differs)}")
        dest.parent.mkdir(parents=True, exist_ok=True)
        dest.write_text("\n".join(lines) + "\n")
        print(f"export: {count} glyphs in {dest}")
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
    for x in (c, m, s):
        x.add_argument("--free", action="store_true", help="the bundled free fonts (after free-setup)")
    fs = sub.add_parser("free-setup")
    fs.add_argument("--force", action="store_true")
    fs.add_argument("--container", help="name of the Docker container")
    e = sub.add_parser("export")
    e.add_argument("--out", type=Path, default=FREE_DATA)
    e.add_argument("--variants-out", type=Path, default=FREE_VARIANT_DATA)
    args = ap.parse_args()
    global FREE
    FREE = getattr(args, "free", False)
    if args.step == "free-setup":
        return free_setup(args)
    if args.step == "export":
        return export(args)
    if getattr(args, "no_cleanup", False):
        EXTRA_ARGS.append("--no-cleanup")
    if args.step == "faces":
        for f in faces().values():
            print(f"{f['key']:12} {f['full_name']:44} {f['font_name']}")
        return 0
    return {"collect": collect, "compare": compare, "show": show}[args.step](args)


if __name__ == "__main__":
    sys.exit(main())
