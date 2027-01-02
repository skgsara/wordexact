#!/usr/bin/env python3
"""Run the scripts that use the real wp-gui in Xvfb, several at a time.

Each part has an X server of its own, so they do not see each other's windows and keys. The long
scripts are split into their checks. Prints one line for each part; the output of a part that
failed is printed in full.

  python3 scripts/run_gui_checks.py [--jobs 4] [--display 140] [--font 'DejaVu Sans'] [--only REGEX]

Dialogs grow with the font of the system, so a check must find its controls by name. GitHub's
machine draws them in DejaVu Sans, wider than most: --font DejaVu Sans shows here what fails there.

Needs debug builds of wp-gui and wp-cli, Xvfb, xdotool, xauth and ImageMagick.
"""

from __future__ import annotations

import argparse
import os
import queue
import re
import subprocess
import sys
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
WHOLE = ("test_phase3_gui_xvfb.py", "test_phase6_gui_xvfb.py", "test_phase7_mdi_xvfb.py")
SPLIT = ("test_safe_saving_xvfb.py", "test_phase14_gui_xvfb.py", "test_editing_xvfb.py",
         "test_tools_gui_xvfb.py", "test_graphics_gui_xvfb.py", "test_help_xvfb.py",
         "test_file_menu_xvfb.py")


def checks_of(script: str) -> list[str]:
    """The names a script takes after --only."""
    out = subprocess.run([sys.executable, f"scripts/{script}", "--list"], cwd=ROOT, check=True,
                         capture_output=True, text=True).stdout.split()
    if not out:
        sys.exit(f"{script} lists no checks")
    return out


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--jobs", type=int, default=os.cpu_count() or 2)
    ap.add_argument("--display", type=int, default=140, help="first of --jobs X display numbers to use")
    ap.add_argument("--font", help="the system's font for the dialogs, in place of the one fontconfig gives")
    ap.add_argument("--only", default="", help="only the parts whose name fits this pattern")
    args = ap.parse_args()
    env = dict(os.environ)
    if args.font:
        conf = Path(tempfile.mkdtemp(prefix="wx_font_")) / "fonts.conf"
        conf.write_text('<?xml version="1.0"?><!DOCTYPE fontconfig SYSTEM "fonts.dtd"><fontconfig>'
                        '<include>/etc/fonts/fonts.conf</include><match target="pattern"><edit name="family" mode="assign" '
                        f'binding="strong"><string>{args.font}</string></edit></match></fontconfig>')
        env["FONTCONFIG_FILE"] = str(conf)
    started = time.monotonic()
    parts = [(s, [s]) for s in WHOLE]
    parts += [(f"{s} {name}", [s, "--only", name, "--shots", f"reference/gui_checks/{s[5:-3]}_{name}"]) for s in SPLIT for name in checks_of(s)]
    parts = [p for p in parts if re.search(args.only, p[0])]
    if not parts:
        sys.exit("no part fits --only")
    parts.sort(key=lambda p: "recovery" not in p[0])  # the longest first: it waits for a timed backup
    displays: queue.Queue[int] = queue.Queue()
    for n in range(args.jobs):
        displays.put(args.display + n)

    def run(part: tuple[str, list[str]]) -> bool:
        name, (script, *rest) = part
        display = displays.get()
        t = time.monotonic()
        try:
            got = subprocess.run([sys.executable, f"scripts/{script}", "--display", str(display), *rest], cwd=ROOT, env=env,
                                 stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace",
                                 timeout=300)
            ok, text = got.returncode == 0, got.stdout
        except subprocess.TimeoutExpired as e:
            ok, text = False, f"no end after {e.timeout} s\n{e.stdout!r}"
        finally:
            displays.put(display)
        print(f"{'ok    ' if ok else 'FAILED'} {name} ({time.monotonic() - t:.0f} s)", flush=True)
        if not ok:
            print(re.sub("^", "    ", text, flags=re.M), flush=True)
        return ok

    with ThreadPoolExecutor(args.jobs) as pool:
        results = list(pool.map(run, parts))
    print(f"{len(parts)} parts, {results.count(False)} failed; {time.monotonic() - started:.0f} s")
    return 0 if all(results) else 1


if __name__ == "__main__":
    sys.exit(main())
