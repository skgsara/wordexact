#!/usr/bin/env python3
"""Measure character widths and baselines of WP 8.1's faces in its own PostScript.

A document sets the characters in each face at seven sizes near 61 point, and a few
lines at other sizes, each on a page of its own. WP prints it
(wp_print_reference.py, headless). In the PostScript the advance of a letter is
given in whole dots (4 WPU) of `round(W * size / 3000)`, W the width in 1/1000 em;
the seven sizes together leave one value for W, or two neighbours, of which the
even one is taken. The first baseline of a page gives the room above it.

Only numbers come out of this, all of them from WP's output, none from a font or
metrics file. The result is `crates/wp-render/assets/metrics/print-faces.txt`, in the
form of `metrics_table.rs`. Characters that WP takes from another font (its symbol
fonts) are left out.

  python3 scripts/measure_print_faces.py --json faces.json
  python3 scripts/measure_print_faces.py --only symbols --faces Roman-WP Helve-WP Courier-WP --json symbols.json
  python3 scripts/measure_print_faces.py --json faces.json --symbols symbols.json \\
      --table crates/wp-render/assets/metrics/print-faces.txt
  python3 scripts/measure_print_faces.py --only marks     # print-marks.txt: superscript and em dash

About 40 seconds a face. Needs Docker and the set-up of wp_print_reference.py.
"""
from __future__ import annotations

import argparse
import json
import os
import re
import subprocess
import sys
import tempfile
import unicodedata
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import compare_real_files as C  # noqa: E402
import measure_wp_widths as M  # noqa: E402
import wp_print_reference as P  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent
TABLES = ROOT / "crates/wp-render/assets/metrics"
# Name for WP; name in the table, where it is another one.
FACES = [
    "Roman-WP", "Roman-WP Bold", "Roman-WP Italic", "Roman-WP BoldItalic",
    "Helve-WP", "Helve-WP Bold", "Helve-WP Italic", "Helve-WP BoldItalic",
    "Courier-WP", "Courier-WP Bold", "Courier-WP Italic", "Courier-WP BoldItalic",
    "Bitstream Arrus", "Bitstream Arrus Bold", "Bitstream Arrus Italic", "Bitstream Arrus Bold Italic",
    "Humanist 521 Condensed", "Humanist 521 Bold Condensed", "Humanist 521 Light",
    "Zurich", "Zurich Bold", "Zurich Bold Italic",  # WP has no Zurich Italic and prints Bank Gothic for it
    "University Roman", "Bitstream Oz Handicraft", "Elegant Garamond", "Classical Garamond Bold Italic",
    "American Garamond Bold", "Baker Signet", "Bernhard Modern", "Bernhard Modern Bold", "Caslon Openface",
    "Brush 738", "Onyx", "Ribbon 131 Bold", "Engravers' Gothic", "Park Avenue", "Bank Gothic Medium",
    "Aachen", "Letter Gothic 12 Pitch", "Century-WP", "Bodoni-WP Bold",
    # Faces in which the window draws the fonts of a printer (docs/re/29, section 9.13).
    "Dutch 766", "Dutch 823", "Humanist 521", "Humanist 521 Bold", "Humanist 521 Italic", "Humanist 521 Bold Italic",
]
FOR_WP = {"Humanist 521 Bold Condensed": "Humanist 521 Condensed Bold"}
SIZES = (3090, 3083, 3076, 3097, 3069, 3041, 3006)
LINE_SIZES = (350, 400, 450, 500, 550, 600, 700, 800, 900, 1000, 1200, 1400, 1800, 2400)
CHARS = [(0, n) for n in range(33, 127)]
MARK = "@@@"


def accented(codes: range) -> list[tuple[int, int]]:
    """Set and number of letters given by their codes in CP1252."""
    out = []
    text = bytes(codes).decode("cp1252")
    with tempfile.TemporaryDirectory() as tmp:
        f = Path(tmp) / "x.wpd"
        run_cli([{"cmd": "type_text", "text": text}, {"cmd": "save_wpd", "path": str(f)}])
        data = f.read_bytes()
        for code in M.raw_codes(data[C.u32(data, 4):]):
            if code[0] == 0xF0 and code[2] == 1:
                out.append((code[2], code[1]))
    return out


CLI = ROOT / "target/release/wp-cli"


def run_cli(commands: list[dict]) -> None:
    r = subprocess.run([str(CLI), "json"], input="\n".join(map(json.dumps, commands)) + "\n",
                       capture_output=True, text=True)
    if r.returncode or '"ok":false' in r.stdout:
        sys.exit(f"wp-cli json failed: {r.stderr[-300:]}{r.stdout[-300:]}")


def document(face: str, sizes: tuple[int, ...], chars: list[tuple[int, int]], dest: Path, plain: bool = False) -> None:
    cmds = []
    for s in sizes:
        cmds += [{"cmd": "insert_font_face", "family": FOR_WP.get(face, face), "size_pt": s / 50},
                 {"cmd": "type_text", "text": MARK}, {"cmd": "insert_hard_page"}]
    run_cli(cmds + [{"cmd": "save_wpd", "path": str(dest)}])
    data = dest.read_bytes()
    start = C.u32(data, 4)
    parts = bytes(data[start:]).split(MARK.encode())
    assert len(parts) == len(sizes) + 1, len(parts)
    enc = [bytes([n]) if s == 0 else bytes([0xF0, n, s, 0xF0]) for s, n in chars]
    lines = b"\xCC".join(b"".join(enc[k:k + 6]) for k in range(0, len(enc), 6))
    body = bytearray(parts[0])
    for s, rest in zip(sizes, parts[1:]):
        body += (b"x\xCCx" if s in LINE_SIZES and not plain else lines) + rest
    out = bytearray(data[:start] + body)
    if C.u32(out, 20):
        out[20:24] = len(out).to_bytes(4, "little")
    dest.write_bytes(bytes(out))


def solve(font: str, sizes: tuple[int, ...], found: dict[int, list[tuple[str, int]]], chars) -> dict:
    """Possible widths of each character from its advance at each size."""
    allowed: dict[tuple[int, int], set[int]] = {}
    for s in sizes:
        for ch, (name, adv) in zip(chars, found.get(s, [])):
            fits = {w for w in range(0, 2200) if 4 * (((2 * w * s + 3000) // 6000 + 2) // 4) == adv}
            if re.sub(r"\d{4,}$", "", name) != font:
                fits = set()
            allowed[ch] = allowed.get(ch, fits) & fits
    return {c: sorted(v) for c, v in allowed.items() if v}


def letters(ps: Path | None, count: int) -> list[tuple[str, int]]:
    """Font and advance of every letter; nothing when WP did not print all of them."""
    if ps is None:
        return []
    info = P.parse_ps(ps.read_bytes())
    out = [(r["font"], info["fonts"][r["font"]]["adv"][c])
           for page in info["page_list"] for r in page["runs"] for c in r["codes"]]
    return out if len(out) == count else []


def first_lines(ps: Path) -> dict[int, tuple[int, int]]:
    """By size the room above the first baseline of a page, and the height of a line."""
    pages = [sorted({r["y"] for r in page["runs"]}) for page in P.parse_ps(ps.read_bytes())["page_list"]]
    pages = [ys for ys in pages if ys]
    assert len(pages) == len(LINE_SIZES), len(pages)
    return {s: (ys[0] - 1200, ys[1] - ys[0]) for s, ys in zip(LINE_SIZES, pages)}


SYMBOL_SETS = {1: range(0, 242), 4: range(0, 103), 5: range(0, 255), 6: range(0, 239), 7: range(0, 230),
               8: range(0, 219), 10: range(0, 250)}


def print_symbols(face: str, container: str) -> dict:
    """Widths of the characters of WP's sets that `face` takes from symbol fonts, and the names of these."""
    chars = [(st, n) for st, r in SYMBOL_SETS.items() for n in r]
    groups = [chars[k:k + 24] for k in range(0, len(chars), 24)]
    sizes, widths, fonts = SIZES[:4], {}, {}
    with tempfile.TemporaryDirectory() as tmp:
        docs = {(k, s): Path(tmp) / f"{k}_{s}.wpd" for k in range(len(groups)) for s in sizes}
        for (k, s), d in docs.items():
            document(face, (s,), groups[k], d)
        got = P.print_files(list(docs.values()), Path(tmp) / "ps", timeout=12, name=container)
        for k, group in enumerate(groups):
            found = {s: letters(got[docs[k, s]], len(group)) for s in sizes}
            if not all(found.values()):
                print(f"{face}: {group[0]} to {group[-1]} not printed", flush=True)
                continue
            for i, ch in enumerate(group):
                name = re.sub(r"\d{4,}$", "", found[sizes[0]][i][0])
                fonts[f"{ch[0]},{ch[1]}"] = name
                one = solve(name, sizes, {s: [found[s][i]] for s in sizes}, [ch])
                if ch in one:
                    widths[f"{ch[0]},{ch[1]}"] = one[ch]
    print(f"{face}: {len(widths)} characters from {sorted(set(fonts.values()))}", flush=True)
    return {"widths": widths, "fonts": fonts}


MARK_SIZES = (8, 9, 10, 11, 12, 13, 14, 15, 16, 18, 20, 22, 24, 26, 28, 30, 32, 36, 48)
MARKS_HEAD = """# How far WordPerfect 8.1 raises superscript, and the edges of its printed em dash, in 1/1000 em.
#
# Measured by the project from WP 8.1's own PostScript at 19 sizes from 8 to 48 point:
# scripts/measure_print_faces.py --only marks. See docs/re/09-postscript-pdf-export.md, section 1.6.
"""


def dash_dots(size: int, left: int, right: int) -> int:
    """Advance of the em dash in dots, as `printed::dash_advance` computes it."""
    dots = size * 50 // 12
    a, b = ((2 * em * dots + 1000) // 2000 for em in (left, right))
    return a + (b - a + 7) // 8 * 8


def marks(faces: list[str], container: str) -> str:
    """The text of `print-marks.txt`."""
    import compare_print as PAGES

    out = [MARKS_HEAD]
    with tempfile.TemporaryDirectory() as tmp:
        docs = {}
        for i, face in enumerate(faces):
            cmds = []
            for size in MARK_SIZES:
                cmds += [{"cmd": "insert_font_face", "family": FOR_WP.get(face, face), "size_pt": size},
                         {"cmd": "type_text", "text": "n\u2014no"}]
                for attr in ("Superscript", "Subscript"):
                    toggle = {"cmd": "toggle_attr", "attr": attr}
                    cmds += [toggle, {"cmd": "type_text", "text": "n"}, toggle]
                cmds.append({"cmd": "press_key", "key": "Return"})
            docs[face] = Path(tmp) / f"{i}.wpd"
            run_cli(cmds + [{"cmd": "save_wpd", "path": str(docs[face])}])
        got = P.print_files(list(docs.values()), Path(tmp) / "ps", timeout=12, name=container)
        for face, doc in docs.items():
            letters = [g for page in PAGES.read_wp(got[doc]) for g in page["glyphs"]] if got[doc] else []
            rows = [letters[k:k + 6] for k in range(0, len(letters), 6)]
            if len(rows) != len(MARK_SIZES):
                print(f"{face}: not printed", flush=True)
                continue
            up = [(s, r[0][1] - r[4][1]) for s, r in zip(MARK_SIZES, rows)]
            raise_em = min(range(50, 700), key=lambda em: sum(abs(em * s / 60 - y) for s, y in up))
            out += [f"face {face}", f"raise {raise_em}"]
            dash = [(s, round(r[2][0] - r[1][0]) // 4) for s, r in zip(MARK_SIZES, rows)]
            if dash[-1][1] > 48 * 50 / 12 * 0.7:  # not in a fixed-pitch face
                fits = {(a, b): sum(dash_dots(s, a, b) == d for s, d in dash)
                        for a in range(-60, 61, 2) for b in range(690, 1101, 3)}
                best = max(fits, key=fits.get)
                out.append(f"dash {best[0]} {best[1]}")
                print(f"{face}: raise {raise_em}, dash {best}, {fits[best]} of {len(dash)} sizes", flush=True)
            out.append("")
    return "\n".join(out).rstrip() + "\n"


HEAD = """# Character widths of faces that come with WordPerfect 8.1, in 1/1000 em, and their baselines.
#
# Measured by the project from WP 8.1's own PostScript (scripts/measure_print_faces.py): the advance
# of every character at seven sizes near 61 point, and the first baseline of a page at 14 sizes. Only
# numbers: nothing here was taken from a font file or a font metrics file, and such widths must not
# be added. See docs/re/27-line-breaking.md, section 6.
#
# "vertical 722 270" gives a cap height and a depth that lead to WP's baseline at every size; only their
# difference counts. "0,33 333 408" gives the widths of WP character set 0, numbers 33, 34 and so on.
# "like" names the face that has the characters which WP takes from its symbol fonts.
"""


def split_line(s: int, cap: int, depth: int, leading: int) -> int:
    """Room above the baseline, as `measure::line_split` computes it."""
    wpu = lambda v: (2 * v * s + 3000) // 6000
    em, c, d = s // 3, wpu(cap), wpu(depth)
    rest = em - c - d
    return em + leading - (d + rest // 2 + rest % 2 - leading // 2)


def vertical(lines: dict, fixed: bool) -> tuple[int, int] | None:
    seen = [(int(s), v[0]) for s, v in lines.items()]
    fits = [(c, d) for c in range(500, 900) for d in range(100, 400)
            if all(split_line(s, c, d, 0 if fixed else 24) == a for s, a in seen)]
    return fits[len(fits) // 2] if fits else None


# WP lays the em dash out 754 wide in all its proportional faces: `?Position` in the window behind five
# of them at 48 point, 37 faces. Its print gives other advances, in steps of 8 dots.
EM_DASH = 754


def table(faces: dict, symbols: dict, known: dict[str, set[str]]) -> str:
    """The text of `print-faces.txt`. `known` are characters measured already, by face."""
    low, up = accented(range(0xE0, 0x100)), accented(range(0xC0, 0xE0))
    base = {}
    for codes, chars in ((range(0xE0, 0x100), low), (range(0xC0, 0xE0), up)):
        text = [c for c in bytes(codes).decode("cp1252") if c not in "\xd7\xf7"]
        if len(text) == len(chars):
            base |= {f"{s},{n}": unicodedata.normalize("NFD", c)[0] for (s, n), c in zip(chars, text)}
    out = [HEAD]

    def rows(widths: dict[str, int]) -> None:
        runs: list[tuple[int, int, list[int]]] = []
        for st, n in sorted(tuple(int(x) for x in k.split(",")) for k in widths):
            w = widths[f"{st},{n}"]
            if runs and runs[-1][0] == st and runs[-1][1] + len(runs[-1][2]) == n and len(runs[-1][2]) < 20:
                runs[-1][2].append(w)
            else:
                runs.append((st, n, [w]))
        out.extend(f"{st},{n} " + " ".join(map(str, ws)) for st, n, ws in runs)

    for name, v in symbols.items():
        out.append(f"face WP Symbols {name}")
        rows({k: w[len(w) // 2] for k, w in v["widths"].items() if w[0] >= 30 and k != "4,34"})
        out.append("")
    for name, v in faces.items():
        widths = {k: next((w for w in ws if w % 2 == 0), ws[0]) for k, ws in v["widths"].items()
                  if ws[0] >= 30}  # less is no letter, but a place WP leaves empty
        if widths.get("0,105") != widths.get("0,109"):
            widths["4,34"] = EM_DASH
        for k, letter in base.items():
            plain = widths.get(f"0,{ord(letter)}") if ord(letter) < 127 else None
            if k not in widths and plain:
                widths[k] = plain
        fixed = len({widths.get(f"0,{n}") for n in range(40, 120)}) == 1
        out.append(f"face {name}")
        if fixed:
            out.append("fixed")
        fit = vertical(v["lines"], fixed)
        if fit:
            out.append(f"vertical {fit[0]} {fit[1]}")
        sans = re.search("helve|zurich|humanist|gothic|aachen", name.lower())
        kind = "Courier-WP" if fixed else "Helve-WP" if sans else "Roman-WP"
        if kind in symbols:
            out.append(f"like WP Symbols {kind}")
        rows({k: w for k, w in widths.items() if k not in known.get(name, ())})
        out.append("")
    return "\n".join(out).rstrip() + "\n"


def known_widths() -> dict[str, set[str]]:
    """Characters of each face in `wp-faces.txt`."""
    out: dict[str, set[str]] = {}
    name = ""
    for line in (TABLES / "wp-faces.txt").read_text().splitlines():
        if line.startswith("face "):
            name = line[5:].strip()
        elif re.match(r"\d+,\d+ ", line):
            key, *ws = line.split()
            st, n = key.split(",")
            out.setdefault(name, set()).update(f"{st},{int(n) + i}" for i in range(len(ws)))
    return out


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--faces", nargs="+", default=FACES)
    ap.add_argument("--json", type=Path, help="keep everything that was read, by face")
    ap.add_argument("--container", default=f"wx3_canvas_faces_{os.getpid()}")
    ap.add_argument("--only", choices=("faces", "symbols", "marks"), default="faces", help="what to measure")
    ap.add_argument("--table", type=Path, help="write the table from the JSON files of --json and --symbols")
    ap.add_argument("--symbols", type=Path)
    args = ap.parse_args()
    if args.only == "marks":
        (args.table or TABLES / "print-marks.txt").write_text(marks(args.faces, args.container))
        return 0
    if args.table:
        read_json = lambda p: json.loads(p.read_text()) if p and p.is_file() else {}
        args.table.write_text(table(read_json(args.json), read_json(args.symbols), known_widths()))
        return 0
    if args.only == "symbols":
        args.json.write_text(json.dumps({f: print_symbols(f, args.container) for f in args.faces}))
        return 0
    # WP stops in the middle of a print at an accented capital of most Bitstream faces, so these are
    # measured in WP's own faces only; elsewhere the letter without its accent has to do.
    groups = [CHARS + [(4, n) for n in range(0, 103)], accented(range(0xE0, 0x100)), accented(range(0xC0, 0xE0))]
    groups_of = lambda f: groups if "-WP" in f else groups[:2]
    out = {}
    for start in range(0, len(args.faces), 3):
        faces = args.faces[start:start + 3]
        with tempfile.TemporaryDirectory() as tmp:
            docs = {}
            for i, f in enumerate(faces):
                docs[f, 0, 0] = Path(tmp) / f"{i}.wpd"
                document(f, LINE_SIZES, [], docs[f, 0, 0])
                for s in SIZES:
                    for k, chars in enumerate(groups_of(f)):
                        docs[f, s, k] = Path(tmp) / f"{i}_{s}_{k}.wpd"
                        document(f, (s,), chars, docs[f, s, k])
            got = P.print_files(list(docs.values()), Path(tmp) / "ps", timeout=12, name=args.container)
            for f in faces:
                found = [{s: letters(got[docs[f, s, k]], len(chars)) for s in SIZES} for k, chars in enumerate(groups_of(f))]
                if not found[0][SIZES[0]]:
                    print(f"{f}: not printed", flush=True)
                    continue
                font = re.sub(r"\d{4,}$", "", found[0][SIZES[0]][0][0])
                widths = {}
                for part, chars in zip(found, groups_of(f)):
                    widths |= solve(font, SIZES, part, chars)
                lines = first_lines(got[docs[f, 0, 0]])
                print(f"{f}: {font}, {len(widths)} characters, {sum(len(v) == 1 for v in widths.values())} exact, "
                      f"lines {lines[600]}", flush=True)
                out[f] = {"font": font, "lines": lines, "widths": {f"{s},{n}": v for (s, n), v in widths.items()}}
        if args.json:
            args.json.write_text(json.dumps(out))
    return 0


if __name__ == "__main__":
    sys.exit(main())
