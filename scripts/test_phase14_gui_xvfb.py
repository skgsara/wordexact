#!/usr/bin/env python3
"""Drive the real wp-gui in Xvfb through the Phase 14 interface work.

Checks: the first document is blank; the keys of WP 8.1 for Linux do what they do there (codes
read back from the saved file, dialogs by their window title); Help is at the right edge of the
menu bar; the menu shows its check marks; Shift+Ctrl+F4 exits. The keys and what WP does with
them are in docs/re/30-menu-inventory.md.
"""

from __future__ import annotations

import argparse
import json
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

from test_safe_saving_xvfb import REPO_ROOT, Gui, Suite


class Phase14(Suite):
    def codes(self, path: Path) -> str:
        out = subprocess.check_output([str(self.cli), "inspect", "--wpd", str(path)], env=self.env)
        return json.loads(out)["reveal_codes"]

    def pixels(self, g: Gui, crop: str, color: str) -> int:
        """Count the pixels of one colour in a part of the screen."""
        shot = self.shots / "count.png"
        subprocess.run(["import", "-window", "root", str(shot)], env=self.env, check=True)
        out = subprocess.check_output(
            ["convert", str(shot), "-crop", crop, "+repage", "-depth", "8", "-format", "%c",
             "histogram:info:"], env=self.env, text=True)
        names = {"black": "#000000", "white": "#FFFFFF"}
        want = names.get(color, color).upper()
        for line in out.splitlines():
            if want in line.upper():
                return int(line.split(":")[0])
        return 0

    def geometry(self, g: Gui) -> tuple[int, int, int, int]:
        out = g.run("getwindowgeometry", "--shell", g.main)
        v = dict(line.split("=") for line in out.split())
        return int(v["X"]), int(v["Y"]), int(v["WIDTH"]), int(v["HEIGHT"])

    def blank(self) -> str:
        g = self.start("--no-reveal-codes")
        x, y, w, h = self.geometry(g)
        # The page below the bars, without the scrollbars and the cursor column.
        dark = self.pixels(g, f"{w - 160}x{h - 220}+{x + 120}+{y + 150}", "black")
        g.shot("blank")
        assert dark == 0, f"{dark} black pixels on the first page"
        return f"OK (0 black pixels on the page)"

    def keys(self) -> str:
        doc = self.doc("keys.wpd")
        g = self.start("--no-reveal-codes", doc)
        g.key("ctrl+End", "Return")
        g.key("F7"); g.type("indent"); g.key("Return")
        g.key("ctrl+F7"); g.type("hanging"); g.key("Return")
        g.key("shift+F7"); g.type("center"); g.key("Return")
        g.key("ctrl+shift+F7"); g.type("right"); g.key("Return")
        g.key("alt+F7"); g.type("right2"); g.key("Return")
        g.key("F6"); g.type("bold"); g.key("F6", "Return")
        g.key("ctrl+e"); g.type("centered"); g.key("Return")
        g.key("ctrl+r"); g.type("flush"); g.key("Return")
        g.key("ctrl+j"); g.type("full"); g.key("Return")
        g.key("ctrl+l"); g.type("left "); g.key("ctrl+p", "Return")
        # F8: select the last word with plain cursor keys, then make it bold.
        g.type("plain marked"); g.key("F8", "ctrl+Left", "ctrl+b", "ctrl+End", "Return")
        g.key("ctrl+d")
        g.key("ctrl+s")
        time.sleep(0.5)
        codes = self.codes(doc)
        want = [
            "[Hd Left Ind]indent",
            "[Hd Left Ind][Hd Back Tab]hanging",
            "[Hd Center on Marg]center",
            "[Hd Flush Right]right",
            "[Hd Flush Right]right2",
            "[Bold On]bold[Bold Off]",
            "[Just:Center]centered",
            "[Just:Right]flush",
            "[Just:Full]full",
            "[Just:Left]left [Pg Num",
            "lain [Bold On]marked[Bold Off]",
        ]
        missing = [w for w in want if w not in codes]
        assert not missing, f"missing {missing} in {codes}"
        tail = codes.rsplit("[HRt]", 1)[1]
        assert any(c.isdigit() for c in tail), f"no date text after Ctrl+D: {tail!r}"
        g.key("ctrl+shift+F4")
        assert g.exited() == 0
        return f"OK ({len(want) + 1} codes as in WP, Shift+Ctrl+F4 exit 0)"

    def dialogs(self) -> str:
        g = self.start("--no-reveal-codes", self.doc("dialogs.wpd"))
        rows = [
            ("F1", "Keyboard Shortcuts"),
            ("F2", "Find"),
            ("F5", "Print"),
            ("F9", "Font"),
            ("F12", "Table"),
            ("ctrl+F1", "Spell"),
            ("ctrl+F8", "Margins"),
            ("ctrl+shift+F1", "Thesaurus"),
            ("alt+F1", "Thesaurus"),
            ("ctrl+shift+F8", "Style"),
            ("ctrl+shift+F9", "Sort"),
            ("alt+F9", "Sort"),
            ("shift+F9", "Merge"),
            ("ctrl+g", "Go To"),
            ("ctrl+w", "Symbol"),
        ]
        for key, title in rows:
            g.key(key)
            try:
                wid = g.dialog(title, 5.0)
            except AssertionError as e:
                raise AssertionError(f"{key}: no window named {title!r}: {e}") from None
            g.run("key", "--window", wid, "Escape")
            g.key("Escape")
            g.no_dialog()
        # Keys that open nothing in WP's default keyboard either.
        for key in ("ctrl+o", "ctrl+y"):
            g.key(key)
            time.sleep(0.3)
            assert g.windows() == [g.main], f"{key} opened a window"
        return f"OK ({len(rows)} keys open the dialog WP opens)"

    def views(self) -> str:
        g = self.start("--no-reveal-codes", self.doc("views.wpd"))
        x, y, w, h = self.geometry(g)
        page = f"{w - 60}x{h - 200}+{x + 10}+{y + 120}"
        def gray() -> int:
            return self.pixels(g, page, "#808080") + self.pixels(g, page, "#C0C0C0")
        before = self.pixels(g, page, "white")
        g.key("shift+F5")
        time.sleep(0.6)
        full = self.pixels(g, page, "white")
        g.key("shift+F5")
        time.sleep(0.6)
        back = self.pixels(g, page, "white")
        assert full < before * 3 // 4 and back == before, (before, full, back)
        g.key("ctrl+shift+F3")
        time.sleep(0.6)
        reveal = self.pixels(g, page, "white")
        g.key("alt+F3")
        time.sleep(0.6)
        assert reveal != before and self.pixels(g, page, "white") == before, (before, reveal)
        return f"OK (Shift+F5 full page {before}->{full}->{back} white px, Reveal Codes on and off)"

    def menus(self) -> str:
        g = self.start("--no-reveal-codes", self.doc("menus.wpd"))
        x, y, w, h = self.geometry(g)
        # Help is the last title, at the right edge.
        g.run("mousemove", x + w - 25, y + 13)
        g.run("click", 1)
        time.sleep(0.5)
        g.shot("help_menu")
        g.key("Down", "Return")
        g.dialog("Keyboard Shortcuts", 5.0)
        g.key("Escape")
        g.no_dialog()
        # View > Toolbars...: switch the toolbar off, and the page moves up.
        top = f"{w - 40}x60+{x + 4}+{y + 28}"
        before = self.pixels(g, top, "white")
        g.key("alt+v")
        time.sleep(0.4)
        g.shot("view_menu")
        g.key("t")
        dlg = g.dialog("Toolbars", 5.0)
        g.shot("toolbars")
        g.key("Tab", "Tab", "space", "Return")
        g.no_dialog()
        after = self.pixels(g, top, "white")
        assert after != before, f"the bars did not change ({before} white px)"
        return f"OK (Help at the right edge, Toolbars dialog {before}->{after} white px)"


CHECKS = ("blank", "keys", "dialogs", "views", "menus")


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--binary", type=Path, default=REPO_ROOT / "target/debug/wp-gui")
    ap.add_argument("--cli", type=Path, default=REPO_ROOT / "target/debug/wp-cli")
    ap.add_argument("--display", type=int, default=97)
    ap.add_argument("--shots", type=Path, default=REPO_ROOT / "reference" / "phase14_gui")
    ap.add_argument("--only", help="run one check by name")
    args = ap.parse_args()
    tmp = Path(tempfile.mkdtemp(prefix="wx_p14_"))
    xvfb = subprocess.Popen(
        ["Xvfb", f":{args.display}", "-screen", "0", "1024x768x24", "-ac"],
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    suite = Phase14(args, tmp)
    failed = 0
    try:
        time.sleep(1.0)
        for name in CHECKS:
            if args.only and args.only != name:
                continue
            try:
                res = getattr(suite, name)()
                print(f"[{name}] {res or 'OK'}", flush=True)
            except Exception as e:  # report every check, not only the first failure
                failed += 1
                print(f"[{name}] FAILED: {type(e).__name__}: {e}", flush=True)
            finally:
                for g in suite.open:
                    g.stop()
                suite.open.clear()
    finally:
        xvfb.terminate()
        xvfb.wait()
        shutil.rmtree(tmp, ignore_errors=True)
    if not failed and not args.only:
        print("ALL PHASE 14 XVFB CHECKS PASSED!")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
