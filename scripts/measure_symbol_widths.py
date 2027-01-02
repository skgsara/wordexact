#!/usr/bin/env python3
"""Measure how wide WP 8.1 sets the characters of its own sets 1 to 10 (accents, box drawing, signs, Greek, Cyrillic).

WP takes them from symbol fonts of its own, whatever the font of the text, so one table does for all
proportional faces and one for the fixed-pitch ones. As `measure_wp_widths.py` does, every character is set at
60 point and a macro reads `?Position` behind it. Only numbers come out of this, none from a font file.

  python3 scripts/measure_symbol_widths.py --display 112 --out crates/wp-render/assets/metrics/symbols.txt

Needs the reference set-up, Docker and Xvfb; about 10 minutes.
"""
from __future__ import annotations

import argparse
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import measure_wp_widths as M  # noqa: E402

# How many characters each set has.
SETS = {1: 242, 2: 145, 3: 88, 4: 102, 5: 255, 6: 238, 7: 228, 8: 219, 9: 123, 10: 250}

HEAD = """# Widths of the characters of WordPerfect 8.1's sets 1 to 10, in 1/1000 em.
#
# Measured by the project in live WP 8.1 (scripts/measure_symbol_widths.py): every character was set at 60 point,
# where WP's advance in WPU is the width in 1/1000 em, and a macro read the cursor position behind it. Only
# numbers: nothing here was taken from a font file or a font metrics file, and such widths must not be added.
#
# "8,0 722 541" gives the widths of WP character set 8, numbers 0, 1 and so on. `-` is a character WP does not show.
"""


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--display", type=int, required=True)
    ap.add_argument("--out", type=Path, required=True)
    ap.add_argument("--sets", type=int, nargs="+", default=list(SETS))
    ap.add_argument("--source", type=Path, default=M.FACES[0][1], help="a document that begins in the face to measure")
    ap.add_argument("--bold", action="store_true")
    ap.add_argument("--face", help="name of the font descriptor in it, if the document changes to the face")
    a = ap.parse_args()
    lines = [HEAD]
    for number in a.sets:
        # The functions of the other script read this.
        M.CHARS = [(number, n) for n in range(SETS[number])]
        doc = M.document(a.source, a.face, (M.BOLD,) if a.bold else ())
        widths = M.measure([doc], a.display)[0]
        got = [widths[c] for c in M.CHARS]
        for k in range(0, len(got), 20):
            lines.append(f"{number},{k} " + " ".join(str(v) if v > 0 else "-" for v in got[k:k + 20]))
        print(lines[-1], flush=True)
        a.out.write_text("\n".join(lines) + "\n")
    return 0


if __name__ == "__main__":
    sys.exit(main())
