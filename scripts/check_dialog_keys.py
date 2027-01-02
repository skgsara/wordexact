#!/usr/bin/env python3
"""The dialogs of the menus can be used with the keyboard alone.

Opens every dialog of the list of gate_phase14_menus.py and presses Tab until it comes around: every control that
can be used has to get the keyboard. Then Escape has to close the dialog. What fails is printed, and the exit code is 1.

  python3 scripts/check_dialog_keys.py [--jobs 2] [--display 130] [--only REGEX] [--show]

`--show` prints the way Tab takes. Needs debug builds of wp-gui and wp-cli, Xvfb, xdotool, and the documents
that `gate_phase14_menus.py wp` keeps.
"""

from __future__ import annotations

import argparse
import queue
import re
import sys
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import gate_phase14_menus as G
from gui_widgets import Row, read_rows

# They open no dialog with a title: the codes of the style stand in the window, and a message says that there is no link.
NOT_HERE = ("File > Document > Current Document Style...", "Insert > Spreadsheet/Database > Edit Link...")
USED = {"Input", "Choice", "Check", "Radio", "Button", "Default", "Toggle", "MenuButton", "List"}


class Keys(G.Ours):
    """Opens a dialog as the gate does and then goes through it."""

    found: list[str]
    way: list[str]

    def drive(self, c, out, home, names, p) -> str:
        before = {w[0].label for w in read_rows(names)} if names.exists() else set()
        title = super().drive(c, out, home, names, p)
        if not title or c.kind != "dialog":
            self.found.append("no dialog")
            return title
        self.keys(title, names, before)
        return title

    def window(self, title: str, names: Path) -> list[Row] | None:
        time.sleep(0.19)  # the list is written every 0.15 s
        return next((w for w in read_rows(names) if w[0].label == title), None)

    def keys(self, title: str, names: Path, _before: set) -> None:
        wid = next(w for w, n in self.s.windows().items() if n == title)
        # No window manager runs that would do this.
        self.s.xdo("windowfocus", "--sync", wid)
        window = self.window(title, names)
        if window is None:
            self.found.append("the dialog went away")
            return
        place = lambda r: (r.kind, r.x, r.y)
        # Something in a list or field is a part of it.
        want = {place(r): r for r in window[1:] if r.kind in USED and r.active and r.focus
                # The arrows beside a number do what its field does with the arrow keys.
                and (r.entries or r.kind != "MenuButton") and (r.label or r.kind not in ("Button", "MenuButton") or r.w > 24)}
        seen: list = []
        if not any(r.focus == 2 for r in window):
            self.found.append("no control has the keyboard at first")
        for _ in range(len(want) + 4):
            now = next((r for r in (window or []) if r.focus == 2), None)
            if now is not None:
                if seen and place(now) == seen[0] and len(seen) > 1:
                    break
                if place(now) not in seen:
                    seen.append(place(now))
                    self.way.append(f"{now.kind} {now.label!r}")
            self.s.xdo("key", "Tab")
            window = self.window(title, names)
        self.found += [f"Tab does not reach {r.kind} {r.label!r} at {r.x},{r.y}" for k, r in want.items() if k not in seen]
        self.s.xdo("key", "Escape")
        time.sleep(0.3)
        if self.window(title, names) is not None:
            self.found.append("Escape does not close it")


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--jobs", type=int, default=2)
    ap.add_argument("--display", type=int, default=130)
    ap.add_argument("--only", default="")
    ap.add_argument("--show", action="store_true")
    args = ap.parse_args()
    rows = [c for c in G.commands(None) if c.kind == "dialog" and c.path not in NOT_HERE and re.search(args.only, c.path)]
    docs, out = G.make_documents(), G.KEPT / "keys"
    out.mkdir(parents=True, exist_ok=True)
    todo: queue.Queue = queue.Queue()
    for c in rows:
        todo.put(c)
    bad = []

    def worker(display: int) -> None:
        screen = G.Screen(display)
        ours = Keys(screen, docs)
        try:
            while True:
                try:
                    c = todo.get_nowait()
                except queue.Empty:
                    return
                ours.found, ours.way = [], []
                try:
                    ours.run(c, out)
                except (RuntimeError, StopIteration) as e:
                    ours.found.append(f"failed: {e!r}")
                if args.show:
                    print(f"{c.path}: {' > '.join(ours.way)}", flush=True)
                for f in ours.found:
                    bad.append(c.path)
                    print(f"{c.path}: {f}", flush=True)
        finally:
            screen.close()

    with ThreadPoolExecutor(args.jobs) as pool:
        list(pool.map(worker, [args.display + k for k in range(args.jobs)]))
    print(f"{len(rows) - len(set(bad))} of {len(rows)} dialogs can be used with the keyboard alone")
    return bool(bad)


if __name__ == "__main__":
    sys.exit(main())
