#!/usr/bin/env python3
"""Measure the character widths of WP 8.1's own faces in the live program.

For each face a document is made from a file that already selects it: the
font codes of that file, with a size of 60 point written into them, then the
characters 33 to 126, four to a line. At 60 point WP's advance in WPU is the
width in 1/1000 em. A PerfectScript macro steps over the characters and
records `?Position` after each one; the differences are the widths.

Only numbers come out of this, none of them from a font or metrics file. The
result is `crates/wp-render/assets/metrics/wp-faces.txt`.

  python3 scripts/measure_wp_widths.py --display 232 --out crates/wp-render/assets/metrics/wp-faces.txt

Needs the reference set-up of scripts/setup_reference.sh (the shipped
templates and one corpus file are the sources), Docker and Xvfb. About a
minute a face.
"""

from __future__ import annotations

import argparse
import os
import struct
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import compare_real_files as C  # noqa: E402
import wp_line_probe as P  # noqa: E402

TEMPLATES = C.SYSROOT / "usr/lib/wp8/wpexpdocs/us"
BOLD, ITALIC = 0x0C, 0x08

# Face name as wordexact knows it, source file, name of the font descriptor whose
# font code is used (None: the initial font of the file), attributes.
FACES = [
    ("Roman-WP", C.CORPUS / "wp61_81_bare/c4ad052906d7_417548.wp", None, ()),
    ("Roman-WP Bold", C.CORPUS / "wp61_81_bare/c4ad052906d7_417548.wp", None, (BOLD,)),
    ("Roman-WP Italic", C.CORPUS / "wp61_81_bare/c4ad052906d7_417548.wp", None, (ITALIC,)),
    ("Roman-WP BoldItalic", C.CORPUS / "wp61_81_bare/c4ad052906d7_417548.wp", None, (BOLD, ITALIC)),
    ("Bitstream Arrus", TEMPLATES / "fax1.wpt", "Bitstream Arrus", ()),
    ("Bitstream Arrus Bold", TEMPLATES / "fax1.wpt", "Bitstream Arrus", (BOLD,)),
    ("Bitstream Arrus Italic", TEMPLATES / "fax1.wpt", "Bitstream Arrus", (ITALIC,)),
    ("Bitstream Arrus Bold Italic", TEMPLATES / "fax1.wpt", "Bitstream Arrus", (BOLD, ITALIC)),
    ("Humanist 521 Condensed", TEMPLATES / "attend.wpt", "Humanist 521 Condensed", ()),
    ("Humanist 521 Bold Condensed", TEMPLATES / "attend.wpt", "Humanist 521 Condensed", (BOLD,)),
    ("Helve-WP", TEMPLATES / "agenda.wpt", "Arial Regular", ()),
    ("Helve-WP Bold", TEMPLATES / "agenda.wpt", "Arial Regular", (BOLD,)),
    ("Helve-WP Italic", TEMPLATES / "agenda.wpt", "Arial Regular", (ITALIC,)),
    ("Helve-WP BoldItalic", TEMPLATES / "agenda.wpt", "Arial Regular", (BOLD, ITALIC)),
]

CHARS = list(range(33, 127))
PER_LINE = 4
SIZE_50PT = 3000

MACRO = """Application (A1; "WordPerfect"; Default; "US")
For (i; 1; i <= %d; i + 1)
FileOpen ("/batch/in/" + NumStr(i; 0) + ".wp")
PosDocTop ()
k := 0
r := ""
Repeat
PosCharNext ()
r := r + NumStr(?Position; 5) + ";"
k := k + 1
Until (k > %d)
FileNew ()
Type (r)
HardReturn ()
FileSave ("/batch/out/" + NumStr(i; 0) + "_pos.wpd"; WordPerfect_60!; Yes!)
Close (No!)
Close (No!)
EndFor
"""

HEAD = """# Character widths of faces that come with WordPerfect 8.1, in 1/1000 em.
#
# Measured by the project in live WP 8.1: every character was set at 60 point, where WP's advance in
# WPU is the width in 1/1000 em, and a macro read the cursor position (?Position) after each one
# (scripts/measure_wp_widths.py). Only numbers: nothing here was taken from a font file or a font
# metrics file, and such widths must not be added. See docs/re/27-line-breaking.md, section 6.
#
# "0,33 333 408" gives the widths of WP character set 0, numbers 33, 34 and so on.
"""


def raw_codes(body: bytes) -> list[bytes]:
    """The codes of a document area, each with all its bytes."""
    i, out = 0, []
    while i < len(body):
        b = body[i]
        size = 1 if b < 0xD0 else C.FIXED_LEN.get(b, 1) if b >= 0xF0 else C.u16(body, i + 2)
        out.append(body[i:i + size])
        i += size
    return out


def with_size(code: bytes, size: int) -> bytes:
    """A font size or font face code with another size in both of its size fields."""
    c = bytearray(code)
    nd = (6 + 2 * c[5] if c[4] & 0x80 else 5) + 2
    c[nd:nd + 2] = struct.pack("<H", size)
    c[nd + 6:nd + 8] = struct.pack("<H", size)
    return bytes(c)


def code_of(char: int | tuple[int, int]) -> bytes:
    """A character of set 0, or one given as (set, number)."""
    return bytes([char]) if isinstance(char, int) else bytes([0xF0, char[1], char[0], 0xF0])


def document(source: Path, descriptor: str | None, attributes) -> bytes:
    data = source.read_bytes()
    start = C.u32(data, 4)
    codes = raw_codes(data[start:])
    wpd = C.Wpd(data)
    names = {pid: d[24:].decode("utf-16-le", "ignore").split("\0")[0]
             for pid, (kind, d) in wpd.packets.items() if kind == 0x55}
    size = face = None
    for code in codes:
        if code[0] == 0xD4 and code[1] == 0x1B and code[4] & 0x80 and (size is None or face is None):
            size = code
        if code[0] == 0xD4 and code[1] == 0x1A and code[4] & 0x80 and face is None and size is not None:
            if descriptor is not None and names.get(C.u16(code, 6)) == descriptor:
                face = code
        if size is not None and (face is not None or descriptor is None):
            break
    if size is None or (descriptor is not None and face is None):
        sys.exit(f"{source.name}: no font code for {descriptor!r}")
    body = [with_size(size, SIZE_50PT)] + ([with_size(face, SIZE_50PT)] if face else [])
    body += [bytes([0xF2, a, 0xF2]) for a in attributes]
    for k in range(0, len(CHARS), PER_LINE):
        body += [code_of(n) for n in CHARS[k:k + PER_LINE]] + [b"\xCC"]
    out = bytearray(data[:start] + b"".join(body))
    if C.u32(out, 20):
        out[20:24] = len(out).to_bytes(4, "little")
    return bytes(out)


def measure(docs: list[bytes], display: int) -> list[dict[int, int]]:
    batch = Path(tempfile.mkdtemp(prefix="measure_wp_widths_"))
    files = []
    for i, doc in enumerate(docs):
        files.append(batch / f"face{i}.wpd")
        files[-1].write_bytes(doc)
    steps = len(CHARS) + (len(CHARS) + PER_LINE - 1) // PER_LINE
    P.run(files, display=display, max_lines=steps, stall=240, strip=False, batch=batch, macro=MACRO,
          name=f"{os.environ.get('WORDEXACT_CONTAINER', 'wordexact')}_measure_wp_widths_{display}")
    result = []
    for i in range(1, len(docs) + 1):
        pos = batch / "out" / f"{i}_pos.wpd"
        if not pos.exists():
            sys.exit(f"WP gave no positions for face {i}; see {batch}")
        text = "".join(chr(b) for b, *_ in C.Wpd(pos.read_bytes()).main if b < 0x80)
        xs = [round(float(p.replace('"', "")) * 1200) for p in text.split(";") if p.strip()]
        widths, at = {}, 0
        for k in range(0, len(CHARS), PER_LINE):
            left = None
            for n in CHARS[k:k + PER_LINE]:
                x = xs[at]
                at += 1
                if left is not None:
                    widths[n] = x - left
                else:
                    first = (n, x)
                left = x
            # The line starts where the cursor is after its hard return: at the left margin.
            margin = xs[at] if at < len(xs) else None
            at += 1
            if margin is None:
                sys.exit("too few positions")
            widths[first[0]] = first[1] - margin
        result.append(widths)
    return result


def table(faces: list[tuple[str, dict[int, int]]]) -> str:
    parts = [HEAD.rstrip("\n")]
    for name, widths in faces:
        lines = [f"\nface {name}"]
        for k in range(0, len(CHARS), 20):
            run = CHARS[k:k + 20]
            lines.append(f"0,{run[0]} " + " ".join(str(widths[n]) for n in run))
        parts.append("\n".join(lines))
    return "\n".join(parts) + "\n"


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--display", type=int, required=True, help="free X display number for Xvfb")
    ap.add_argument("--out", type=Path, required=True)
    ap.add_argument("--only", help="part of a face name")
    a = ap.parse_args()
    faces = [f for f in FACES if not a.only or a.only.lower() in f[0].lower()]
    measured = []
    docs = [document(source, descriptor, attributes) for _name, source, descriptor, attributes in faces]
    for (name, *_), widths in zip(faces, measure(docs, a.display)):
        if min(widths.values()) <= 0 or max(widths.values()) > 2000:
            sys.exit(f"{name}: implausible widths {sorted(widths.values())[:3]} .. {max(widths.values())}")
        print(name, [widths[ord(c)] for c in "AMaqi("], flush=True)
        measured.append((name, widths))
    a.out.write_text(table(measured))
    return 0


if __name__ == "__main__":
    sys.exit(main())
