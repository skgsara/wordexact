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

  python3 scripts/measure_print_faces.py --out crates/wp-render/assets/metrics/print-faces.txt
  python3 scripts/measure_print_faces.py --faces "Roman-WP" --check

About 15 seconds a face. Needs Docker and the set-up of wp_print_reference.py.
"""
from __future__ import annotations

import argparse
import json
import os
import re
import subprocess
import sys
import tempfile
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
    "Zurich", "Zurich Bold", "Zurich Italic", "Zurich Bold Italic",
    "University Roman", "Bitstream Oz Handicraft", "Elegant Garamond", "Classical Garamond Bold Italic",
    "American Garamond Bold", "Baker Signet", "Bernhard Modern", "Bernhard Modern Bold", "Caslon Openface",
    "Brush 738", "Onyx", "Ribbon 131 Bold", "Engravers' Gothic", "Park Avenue", "Bank Gothic Medium",
    "Aachen", "Letter Gothic 12 Pitch", "Century-WP", "Bodoni-WP Bold",
]
FOR_WP = {"Humanist 521 Bold Condensed": "Humanist 521 Condensed Bold"}
SIZES = (3090, 3083, 3076, 3097, 3069, 3041, 3006)
LINE_SIZES = (350, 400, 450, 500, 550, 600, 700, 800, 900, 1000, 1200, 1400, 1800, 2400)
CHARS = [(0, n) for n in range(33, 127)]
# WP stops in the middle of a print of about 7 MB, so a face takes several documents.
DOCUMENTS = (LINE_SIZES,) + tuple((s,) for s in SIZES)
MARK = "@@@"


def extended() -> list[tuple[int, int]]:
    """Set and number of the accented letters and signs of CP1252, and all of set 4."""
    out = [(4, n) for n in range(1, 103)]
    text = "".join(ch for b in range(0xC0, 0x100) for ch in [bytes([b]).decode("cp1252")])
    with tempfile.TemporaryDirectory() as tmp:
        f = Path(tmp) / "x.wpd"
        run_cli([{"cmd": "type_text", "text": text}, {"cmd": "save_wpd", "path": str(f)}])
        data = f.read_bytes()
        for code in M.raw_codes(data[C.u32(data, 4):]):
            if code[0] == 0xF0 and (code[2], code[1]) not in out:
                out.append((code[2], code[1]))
    return out


CLI = ROOT / "target/release/wp-cli"


def run_cli(commands: list[dict]) -> None:
    r = subprocess.run([str(CLI), "json"], input="\n".join(map(json.dumps, commands)) + "\n",
                       capture_output=True, text=True)
    if r.returncode or '"ok":false' in r.stdout:
        sys.exit(f"wp-cli json failed: {r.stderr[-300:]}{r.stdout[-300:]}")


def document(face: str, sizes: tuple[int, ...], chars: list[tuple[int, int]], dest: Path) -> None:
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
        body += (b"x\xCCx" if s in LINE_SIZES else lines) + rest
    out = bytearray(data[:start] + body)
    if C.u32(out, 20):
        out[20:24] = len(out).to_bytes(4, "little")
    dest.write_bytes(bytes(out))


def read(files: list[Path], chars: list[tuple[int, int]]) -> dict:
    """Widths by character, and by size the room above the first baseline and the line height."""
    seen, lines = [], {}
    for ps in files:
        info = P.parse_ps(ps.read_bytes())
        for page in info["page_list"]:
            runs = page["runs"]
            ys = sorted({r["y"] for r in runs})
            if len(ys) == 2 and all(r["text"] == "x" for r in runs):
                lines[len(lines)] = (ys[0] - 1200, ys[1] - ys[0])
                continue
            for r in runs:
                adv = info["fonts"][r["font"]]["adv"]
                seen += [(r["font"], adv[c]) for c in r["codes"]]
    if len(lines) != len(LINE_SIZES) or len(seen) != len(chars) * len(SIZES):
        raise ValueError(f"{len(lines)} line pages, {len(seen)} letters for {len(chars) * len(SIZES)}")
    own = re.sub(r"\d{4,}$", "", seen[0][0])
    allowed: dict[tuple[int, int], set[int]] = {}
    for k, (font, adv) in enumerate(seen):
        ch, s = chars[k % len(chars)], SIZES[k // len(chars)]
        if re.sub(r"\d{4,}$", "", font) != own:
            allowed[ch] = set()
            continue
        fits = {w for w in range(0, 2200) if 4 * (((2 * w * s + 3000) // 6000 + 2) // 4) == adv}
        allowed[ch] = allowed[ch] & fits if ch in allowed else fits
    return {"font": own, "widths": {c: sorted(v) for c, v in allowed.items() if v},
            "lines": {s: lines[i] for i, s in enumerate(LINE_SIZES)}}


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--faces", nargs="+", default=FACES)
    ap.add_argument("--json", type=Path, help="keep everything that was read, by face")
    ap.add_argument("--container", default=f"wx3_canvas_faces_{os.getpid()}")
    args = ap.parse_args()
    chars = CHARS + extended()
    out = {}
    for start in range(0, len(args.faces), 3):
        group = args.faces[start:start + 3]
        with tempfile.TemporaryDirectory() as tmp:
            docs = {f: [Path(tmp) / f"{i}_{k}.wpd" for k in range(len(DOCUMENTS))] for i, f in enumerate(group)}
            for f, ds in docs.items():
                for d, sizes in zip(ds, DOCUMENTS):
                    document(f, sizes, chars, d)
            got = P.print_files([d for ds in docs.values() for d in ds], Path(tmp) / "ps", name=args.container)
            for f, ds in docs.items():
                try:
                    r = read([got[d] for d in ds], chars)
                except (ValueError, KeyError, AttributeError) as e:
                    print(f"{f}: not read: {e}", flush=True)
                    continue
                n = sum(len(v) == 1 for v in r["widths"].values())
                print(f"{f}: {r['font']}, {len(r['widths'])} characters, {n} exact, lines {r['lines'][600]}", flush=True)
                out[f] = {"font": r["font"], "lines": r["lines"],
                          "widths": {f"{s},{n}": v for (s, n), v in r["widths"].items()}}
        if args.json:
            args.json.write_text(json.dumps(out))
    return 0


if __name__ == "__main__":
    sys.exit(main())
