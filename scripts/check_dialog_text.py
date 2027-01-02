#!/usr/bin/env python3
"""No text is cut off in a dialog, whatever font the system uses.

Opens every dialog of the menus (the list of gate_phase14_menus.py) once for each font given, and reads from the running
program where its controls stand and how wide their names are (WORDEXACT_WIDGETS). A name that is wider than its button,
runs into the control behind it or over the edge of the window is printed, and the exit code is 1.

  python3 scripts/check_dialog_text.py [--jobs 2] [--display 130] [--fonts 'DejaVu Sans,Liberation Serif'] [--only REGEX]

Needs debug builds of wp-gui and wp-cli, Xvfb, xdotool, the fonts, and the documents
that `gate_phase14_menus.py wp` keeps.
"""

from __future__ import annotations

import argparse
import os
import re
import shutil
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import gate_phase14_menus as G
from gui_widgets import Row, read_rows

FONTS = "DejaVu Sans,Liberation Serif"  # wider than most, and lower
ARROWS = re.compile(r"^@")


def problems(window: list[Row]) -> list[str]:
    """What is cut off in one window. Places are those on the window."""
    out, whole = [], window[0]
    rows = [r for r in window[1:] if r.kind not in ("Group", "List", "MenuBar")]
    for r in rows:
        if not r.label or ARROWS.match(r.label) or not r.label_w:
            continue
        beside = [o for o in rows if o is not r and o.y < r.y + r.h and r.y < o.y + o.h and o.w > 4]
        if r.kind in ("Button", "Default", "Toggle", "MenuButton"):
            # A button with a picture has its QuickTip for a name.
            if r.label_w > r.w and r.w > 30:
                out.append(f"{r.kind} {r.label!r}: {r.label_w} in {r.w}")
        elif r.kind in ("Check", "Radio"):
            end = min([o.x for o in beside if o.x > r.x + 8] + [whole.w])
            if r.x + 18 + r.label_w > end + 2:
                out.append(f"{r.kind} {r.label!r}: ends at {r.x + 18 + r.label_w}, room to {end}")
        elif r.kind in ("Input", "Choice"):
            # Its name stands in front of it, or above.
            start = max([o.x + o.w for o in beside if o.x + o.w <= r.x] + [0])
            if r.x - r.label_w < start - 2 and r.label_w < r.x + r.w and "\n" not in r.label and "\\n" not in r.label:
                out.append(f"{r.kind} {r.label!r}: starts at {r.x - r.label_w}, free from {start}")
    return out


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--jobs", type=int, default=2)
    ap.add_argument("--display", type=int, default=130)
    ap.add_argument("--fonts", default=FONTS)
    ap.add_argument("--only", default="")
    args = ap.parse_args()
    rows = [c for c in G.commands(None) if c.kind == "dialog" and re.search(args.only, c.path)]
    docs = G.KEPT / "docs"  # made by `gate_phase14_menus.py wp`
    bad = 0
    for font in args.fonts.split(","):
        with tempfile.TemporaryDirectory(prefix="wx_fonts_") as d:
            conf = Path(d) / "fonts.conf"
            conf.write_text('<?xml version="1.0"?><!DOCTYPE fontconfig SYSTEM "fonts.dtd"><fontconfig>'
                            '<include>/etc/fonts/fonts.conf</include><match target="pattern"><edit name="family" mode="assign" '
                            f'binding="strong"><string>{font}</string></edit></match></fontconfig>')
            os.environ["FONTCONFIG_FILE"] = str(conf)
            G.KEPT = Path(d)
            shutil.copytree(docs, Path(d) / "docs")
            G.take_ours(rows, [args.display + k for k in range(args.jobs)])
            opened = 0
            for c in rows:
                file = Path(d) / "ours" / f"{c.name}.tsv"
                if not file.exists():
                    continue
                for window in read_rows(file):
                    if any(r.kind == "MenuBar" and len(r.entries) > 150 for r in window):
                        continue
                    opened += 1
                    for p in problems(window):
                        bad += 1
                        print(f"{font}: {c.path} ({window[0].label}): {p}", flush=True)
            print(f"{font}: {opened} windows looked at")
            bad += opened < len(rows) // 2
    return bad > 0


if __name__ == "__main__":
    sys.exit(main())
