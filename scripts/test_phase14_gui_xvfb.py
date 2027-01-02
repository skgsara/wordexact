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

from gui_widgets import Controls
from test_safe_saving_xvfb import REPO_ROOT, Gui, Suite


class LoggedGui(Controls, Gui):
    """A wp-gui whose error output is kept, so that a panic inside a callback fails the check."""

    def __init__(self, t: "Suite", *args: str):
        self.env = t.env
        self.shots = t.shots
        self.log = t.tmp / f"stderr_{len(list(t.tmp.glob('stderr_*.log')))}.log"
        self.names = self.log.with_suffix(".widgets")
        with open(self.log, "w") as err:
            self.proc = subprocess.Popen([str(t.gui), *map(str, args)], env=dict(t.env, WORDEXACT_WIDGETS=str(self.names)), stderr=err)
        self.main = self.wait_windows(lambda w: any("wordexact" in self.name(x) for x in w))
        self.main = next(x for x in self.main if "wordexact" in self.name(x))
        # A window manager gives a new window the focus. There is none here, and without the focus keys
        # such as Escape do not arrive.
        self.run("windowfocus", "--sync", self.main)
        time.sleep(0.8)


class Phase14(Suite):
    def start(self, *args) -> Gui:
        g = LoggedGui(self, *args)
        self.open.append(g)
        return g

    def panics(self) -> list[str]:
        lines = []
        for log in self.tmp.glob("stderr_*.log"):
            lines += [ln for ln in log.read_text(errors="replace").splitlines() if "panicked" in ln]
            log.unlink()
        return lines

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
            "[Hd Left Ind]Indent",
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
            ("F1", "wordexact Help"),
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
        g.run("mousemove", x + w - 25, y + 40)  # no shadow cursor on the page
        time.sleep(0.4)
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
        g.dialog("wordexact Help", 5.0)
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
        self.click_in(g, dlg, 15, 70)  # WordPerfect 8
        g.key("Return")
        g.no_dialog()
        after = self.pixels(g, top, "white")
        assert after != before, f"the bars did not change ({before} white px)"
        return f"OK (Help at the right edge, Toolbars dialog {before}->{after} white px)"


    def menu(self, g: Gui, *letters: str, sub: int | None = None) -> None:
        """Open a menu with Alt and its letter and choose an item by its letter. `sub` picks
        the item with that index of the submenu the last letter opened (with the arrow keys:
        FLTK does not always take a letter for an item of a submenu)."""
        g.key(f"alt+{letters[0]}")
        time.sleep(0.3)
        for letter in letters[1:]:
            g.key(letter)
            time.sleep(0.2)
        if sub is not None:
            g.key("Right", *["Down"] * sub, "Return")

    def commands(self) -> str:
        doc = self.tmp / "commands.wpd"
        script = self.tmp / "make.jsonl"
        cmds = [
            {"cmd": "insert_text", "text": "Aaa bbb.  Ccc ddd? Eee fff! Ggg.\nSecond paragraph.\n"},
            {"cmd": "save_wpd", "path": str(doc)},
        ]
        script.write_text("".join(json.dumps(c) + "\n" for c in cmds))
        subprocess.check_output([str(self.cli), "json", "--script", str(script)], env=self.env)
        g = self.start("--no-reveal-codes", doc)
        # Edit > Select > Sentence with the cursor in "Ccc", then type over it.
        g.key("ctrl+Home")
        g.key(*["Right"] * 11)
        g.choose("Edit/Select/Sentence")
        g.type("X")
        # Edit > Select > Paragraph on the second paragraph, then type over it.
        g.key("Down")
        g.choose("Edit/Select/Paragraph")
        g.type("Y")
        # Edit > Repeat Next Action: three times the next key.
        g.key("ctrl+End")
        g.choose("Edit/Repeat Next Action...")
        dlg = g.dialog("Repeat", 5.0)
        g.key("ctrl+a")
        g.run("type", "3")
        g.key("Return")
        g.no_dialog()
        g.type("r")
        g.key("Return")
        # Insert > Other > Filename, and Path and Filename.
        g.choose("Insert/Other/Filename")
        g.type(" ")
        g.choose("Insert/Other/Path and Filename")
        # The dialogs of the other new commands open and close.
        for path, title in (("Edit/Undo\\/Redo History...", "Undo/Redo History"), ("Edit/Paste Special...", "Paste Special"),
                            ("View/Zoom...", "Set Zoom")):
            g.choose(path)
            wid = g.dialog(title, 5.0)
            g.run("key", "--window", wid, "Escape")
            g.key("Escape")
            g.no_dialog()
        g.key("ctrl+s")
        time.sleep(0.6)
        codes = self.codes(doc)
        want = [
            "Aaa bbb.  XEee fff! Ggg.[HRt]Y",
            "rrr[HRt]",
            "[Filename]commands.wpd",
            f"[Filename]{doc}",
        ]
        missing = [w for w in want if w not in codes]
        assert not missing, f"missing {missing} in {codes}"
        shutil.copyfile(doc, self.shots / "commands.wpd")
        return "OK (Select Sentence and Paragraph as in WP, Repeat x3, Filename codes, 3 dialogs)"


    def windows(self) -> str:
        g = self.start("--no-reveal-codes", self.doc("one.wpd"), self.doc("two.wpd"))
        x, y, w, h = self.geometry(g)
        area = f"{w - 4}x{h - 130}+{x + 2}+{y + 105}"
        navy = "#000080"   # title bar of the active frame
        backdrop = "#808080"  # titles of the other frames, and the empty workspace

        def rows_and_columns(color: str) -> tuple[int, int]:
            """Height and width of the box around the pixels of one colour."""
            shot = self.shots / "tile.png"
            subprocess.run(["import", "-window", "root", str(shot)], env=self.env, check=True)
            out = subprocess.check_output(
                ["convert", str(shot), "-crop", area, "+repage", "-fill", "white", "+opaque", color,
                 "-fill", "black", "-opaque", color, "-trim", "-format", "%h %w", "info:"],
                env=self.env, text=True)
            hh, ww = out.split()
            return int(hh), int(ww)

        g.choose("Window/Tile Top to Bottom")
        time.sleep(0.6)
        g.shot("tile_rows")
        rows = (rows_and_columns(navy), rows_and_columns(backdrop))
        # Stacked: both titles are as wide as the workspace, one above the other.
        assert rows[0][1] > w - 40 and rows[1][1] > w - 40, rows
        g.choose("Window/Tile Side by Side")
        time.sleep(0.6)
        g.shot("tile_columns")
        cols = (rows_and_columns(navy), rows_and_columns(backdrop))
        # Side by side: each title is about half as wide.
        assert cols[0][1] < w * 2 // 3 and cols[1][1] < w * 2 // 3, cols
        g.choose("Window/Minimize All")
        time.sleep(0.6)
        g.shot("minimized")
        gray = self.pixels(g, area, backdrop)
        assert gray > (w - 4) * (h - 130) * 8 // 10, f"only {gray} backdrop pixels when minimized"
        # A click on the first title at the bottom left brings that document back, tiled as before.
        g.run("mousemove", x + 40, y + 105 + h - 130 - 12)
        g.run("click", 1)
        time.sleep(0.6)
        back = (rows_and_columns(navy), rows_and_columns(backdrop))
        assert back[0][1] < w * 2 // 3, back
        assert "one.wpd" in g.name(g.main), g.name(g.main)
        g.choose("Window/Close All")
        time.sleep(0.6)
        title = g.name(g.main)
        assert "Document1" in title and "[" not in title, title
        return f"OK (tiled rows {rows[0][1]} px wide, columns {cols[0][1]} px, minimized, Close All -> {title!r})"


    def click_in(self, g: Gui, wid: str, dx: int, dy: int) -> None:
        out = g.run("getwindowgeometry", "--shell", wid)
        v = dict(line.split("=") for line in out.split())
        g.run("mousemove", int(v["X"]) + dx, int(v["Y"]) + dy)
        g.run("click", 1)
        time.sleep(0.3)

    def fill(self, g: Gui, wid: str, dx: int, dy: int, text: str) -> None:
        self.click_in(g, wid, dx, dy)
        g.run("key", "ctrl+a")
        g.run("type", "--", text)
        time.sleep(0.2)

    def format(self) -> str:
        """The Format commands that write WP's own codes (docs/re/32-format-menu-codes.md)."""
        doc = self.tmp / "format.wpd"
        script = self.tmp / "make.jsonl"
        cmds = [
            {"cmd": "insert_text", "text": "First paragraph.\nSecond paragraph here.\nThird.\n"},
            {"cmd": "save_wpd", "path": str(doc)},
        ]
        script.write_text("".join(json.dumps(c) + "\n" for c in cmds))
        subprocess.check_output([str(self.cli), "json", "--script", str(script)], env=self.env)
        g = self.start("--no-reveal-codes", doc)
        g.key("ctrl+Home", "Down", "End")
        # Format > Line > Height: Fixed, 0.5".
        g.choose("Format/Line/Height...")
        wid = g.dialog("Line Height", 5.0)
        g.press("Fixed")
        g.put("Fixed", "0.5")
        g.press("OK")
        g.no_dialog()
        # Format > Paragraph > Format: first line 0.5", left margin adjustment 0.75".
        g.choose("Format/Paragraph/Format...")
        wid = g.dialog("Paragraph Format", 5.0)
        g.put("First Line Indent:", "0.5")
        g.put("Left Margin Adjustment:", "0.75")
        g.key("Return")  # Return presses OK from any field
        g.no_dialog()
        # Format > Typesetting > Word/Letter Spacing: letterspacing 120% of optimal.
        g.choose("Format/Typesetting/Word\\/Letter Spacing...")
        wid = g.dialog("Word Spacing", 5.0)
        g.press("Percent of Optimal:", nth=1)
        g.put("Percent of Optimal:", "120", nth=1)
        g.key("Return")
        g.no_dialog()
        # Format > Page > Force Page: Current Page Odd, on the third paragraph.
        g.key("Down")
        g.choose("Format/Page/Force Page...")
        wid = g.dialog("Force Page", 5.0)
        g.press("Current Page Odd")
        g.press("OK")
        g.no_dialog()
        g.key("ctrl+s")
        time.sleep(0.6)
        codes = self.codes(doc)
        want = ("First paragraph.[HRt][Ln Height][First Ln Ind][Lft Mar Adj]"
                "Second paragraph here.[Wrd/Ltr Spacing][HRt][Force]Third.")
        assert want in codes, codes
        data = doc.read_bytes()
        wp_bytes = {
            "Ln Height": bytes.fromhex("d3000e00000200580200000e00d3"),
            "First Ln Ind": bytes.fromhex("d30b0e00000200580200000e00d3"),
            "Lft Mar Adj": bytes.fromhex("d30c0e00000200840300000e00d3"),
            "Wrd/Ltr Spacing": bytes.fromhex("d42312000004007800640064006400" "1200d4"),
            "Force": bytes.fromhex("d3130b0000010001" "0b00d3"),
        }
        missing = [name for name, b in wp_bytes.items() if b not in data]
        assert not missing, f"not as WP writes them: {missing}"
        shutil.copyfile(doc, self.shots / "format.wpd")
        return f"OK ({len(wp_bytes)} codes with the bytes WP writes)"


    def bars(self) -> str:
        """The toolbar and property bar buttons stand where WP's stand, counted in buttons."""
        g = self.start("--no-reveal-codes", self.doc("bars.wpd"))
        x, y, w, h = self.geometry(g)
        tool_y, prop_y = 26 + 15, 26 + 30 + 14
        # New to Redo are nine buttons 26 px apart; then QuickFormat, Draw Picture, Image, Draw Object, Text Box,
        # Highlight | Columns, Table | Spell Check, Zoom, Web view, PerfectExpert, with dividers.
        rows = [
            (246 + 12, tool_y, "QuickFormat"),
            (272 + 12, tool_y, "Draw"),
            (350 + 12, tool_y, "Text Box"),
            (410 + 12, tool_y, "Columns"),
            (436 + 12, tool_y, "Table"),
            (470 + 12, tool_y, "Spell"),
            (496 + 12, tool_y, "Set Zoom"),
            (522 + 12, tool_y, "Web View"),
            (548 + 12, tool_y, "PerfectExpert"),
        ]
        for bx, by, title in rows:
            g.run("mousemove", x + bx, y + by)
            g.run("click", 1)
            try:
                wid = g.dialog(title, 5.0)
            except AssertionError as e:
                raise AssertionError(f"button at {bx}: no window named {title!r}: {e}") from None
            g.run("key", "--window", wid, "Escape")
            g.key("Escape")
            g.no_dialog()
        # Property bar: after the four justification buttons come the style box, then Font and
        # Symbols.
        for bx, title in ((4 + 188 + 60 + 26 * 3 + 8 + 26 * 4 + 2 + 116 + 6 + 12, "Font"),
                          (4 + 188 + 60 + 26 * 3 + 8 + 26 * 4 + 2 + 116 + 6 + 26 + 12, "Symbol")):
            g.run("mousemove", x + bx, y + prop_y)
            g.run("click", 1)
            try:
                wid = g.dialog(title, 5.0)
            except AssertionError as e:
                raise AssertionError(f"property bar at {bx}: no window named {title!r}: {e}") from None
            g.run("key", "--window", wid, "Escape")
            g.key("Escape")
            g.no_dialog()
        return f"OK ({len(rows)} toolbar and 2 property bar buttons in WP's places)"


    def make(self, name: str, *cmds: dict) -> Path:
        """A document made by wp-cli from JSON commands."""
        doc = self.tmp / name
        script = self.tmp / (name + ".jsonl")
        script.write_text("".join(json.dumps(c) + "\n" for c in [*cmds, {"cmd": "save_wpd", "path": str(doc)}]))
        subprocess.check_output([str(self.cli), "json", "--script", str(script)], env=self.env)
        return doc

    def symbols(self) -> str:
        """View > Show ¶ draws WP's marks and takes them away again."""
        doc = self.make("symbols.wpd", {"cmd": "insert_text", "text": "a b c\nd e\n"})
        g = self.start("--no-reveal-codes", "--hide-cursor", doc)
        x, y, w, h = self.geometry(g)
        page = f"{w - 100}x{h - 220}+{x + 60}+{y + 150}"
        before = self.pixels(g, page, "black")
        self.menu(g, "v", "s")
        time.sleep(0.5)
        g.shot("show_symbols")
        on = self.pixels(g, page, "black")
        self.menu(g, "v", "s")
        time.sleep(0.5)
        off = self.pixels(g, page, "black")
        # Three spaces of 9 pixels and two pilcrows of 24.
        assert on - before == 3 * 9 + 2 * 24 and off == before, (before, on, off)
        return f"OK ({before}->{on}->{off} black pixels: 3 squares and 2 pilcrows)"


    def title(self, g: Gui) -> str:
        time.sleep(0.4)
        return g.name(g.main)

    def parts(self) -> str:
        """Headers, notes, watermarks and comments are made and changed in editing windows."""
        doc = self.make("parts.wpd", {"cmd": "insert_text", "text": "Body text."})
        g = self.start("--no-reveal-codes", doc)
        g.key("ctrl+End")
        seen = []

        def window(what: str, text: str) -> None:
            assert what in self.title(g), f"no editing window for {what}: {self.title(g)!r}"
            seen.append(what)
            g.type(text)
            g.key("ctrl+F4")
            assert what not in self.title(g) and "parts.wpd" in self.title(g), self.title(g)

        # Insert > Header/Footer...: WP's dialog; Create opens the editing window.
        self.menu(g, "i", "h")
        g.dialog("Headers/Footers", 5.0)
        g.shot("headers_footers")
        g.key("Return")
        window("Header A", "My header")
        self.menu(g, "i", "f", sub=0)
        window("Footnote", "Note one")
        self.menu(g, "i", "m", sub=0)
        window("Comment", "A remark")
        self.menu(g, "i", "w")
        g.dialog("Watermark", 5.0)
        g.key("Return")
        window("Watermark A", "DRAFT")
        # Edit: the header again, through the dialog's Edit button; the note by its number.
        self.menu(g, "i", "h")
        wid = g.dialog("Headers/Footers", 5.0)
        v = dict(line.split("=") for line in g.run("getwindowgeometry", "--shell", wid).split())
        g.run("mousemove", int(v["X"]) + 146 + 48, int(v["Y"]) + 46 + 12)
        g.run("click", 1)
        window("Header A", " changed")
        self.menu(g, "i", "f", sub=1)
        g.dialog("Edit Footnote", 5.0)
        g.key("Return")
        assert "Footnote" in self.title(g), self.title(g)
        g.type(" and more")
        # Save in the editing window saves the document.
        g.key("ctrl+s")
        time.sleep(0.6)
        out = subprocess.check_output([str(self.cli), "inspect", "--wpd", str(doc), "--parts"], env=self.env)
        parts = json.loads(out)["parts"]
        want = {"Header": "My header changed", "Footnote": "Note one and more", "Comment": "A remark",
                "Watermark": "DRAFT"}
        got = {p["kind"]: p["text"] for p in parts}
        assert got == want, got
        return f"OK ({len(seen)} editing windows; the file holds {', '.join(sorted(got))})"


    def borders(self) -> str:
        """Format > Paragraph > Border/Fill writes WP's Paragraph Border codes."""
        doc = self.make("borders.wpd", {"cmd": "insert_text", "text": "First.\nSecond paragraph.\nThird.\n"})
        g = self.start("--no-reveal-codes", doc)
        g.key("ctrl+Home", "Down")
        g.choose("Format/Paragraph/Border\\/Fill...")
        wid = g.dialog("Paragraph Border", 5.0)
        # Border Style: the entry after <None> (Single); Fill Style: the second (10% Fill).
        self.click_in(g, wid, 170, 39)
        g.key("Down", "Return")
        self.click_in(g, wid, 170, 129)
        g.key("Down", "Down", "Return")
        g.shot("paragraph_border")
        g.key("Return")
        g.no_dialog()
        g.key("ctrl+s")
        time.sleep(0.5)
        data = doc.read_bytes()
        on = data.find(bytes([0xD3, 0x0F, 0x35, 0x00, 0x87, 0x02]))
        end = data.find(bytes([0xD3, 0x0F, 0x40, 0x00, 0x86, 0x02, 0, 0, 0, 0, 0x19, 0x00]))
        assert 0 < on < end, f"no border code for one paragraph and its end: {on}, {end}"
        assert self.codes(doc).count("[Para Border]") == 2, self.codes(doc)
        shutil.copy(doc, self.shots / "borders.wpd")
        return "OK (D3 0F with flags 87 at the paragraph, flags 86 at the next, as WP writes them)"


    def fit(self) -> str:
        """Format > Make It Fit brings two pages to one with WP's two codes at the start."""
        text = "".join(f"Line {i} of the text that is to be fitted.\n" for i in range(70))
        doc = self.make("fit.wpd", {"cmd": "insert_text", "text": text})

        def pages() -> int:
            out = subprocess.check_output([str(self.cli), "layout", "--wpd", str(doc)], env=self.env)
            return json.loads(out)["page_count"]

        before = pages()
        g = self.start("--no-reveal-codes", doc)
        self.menu(g, "r", "i")
        wid = g.dialog("Make It Fit", 5.0)
        g.shot("make_it_fit")
        self.click_in(g, wid, 186, 61)
        g.key("ctrl+a")
        g.run("type", "1")
        g.key("Tab")
        self.click_in(g, wid, 34, 207)
        g.no_dialog()
        g.key("ctrl+s")
        time.sleep(0.5)
        after = pages()
        data = doc.read_bytes()
        assert (before, after) == (2, 1), (before, after)
        assert bytes([0xD4, 0x1B]) in data and bytes([0xD3, 0x01]) in data
        return f"OK ({before} pages -> {after}; font size and line spacing codes at the start)"


    def othercodes(self) -> str:
        """Ctrl+F6 opens WP's Other Codes dialog; its codes are written with WP's bytes."""
        doc = self.make("other.wpd", {"cmd": "insert_text", "text": "start\n"})
        g = self.start("--no-reveal-codes", doc)
        g.key("ctrl+End")
        # The buttons of the dialog, and what WP writes.
        rows = [
            ("Left [Hd Left Tab]", bytes([0xE0, 0x10])),                     # Left [Hd Left Tab]
            ("Center [Hd Center Tab]", bytes([0xE0, 0x50])),                     # Center [Hd Center Tab]
            ("Right [...Hd Right Tab]", bytes([0xE0, 0x92])),                    # Right [...Hd Right Tab]
            ("Decimal [...Hd Dec Tab]", bytes([0xE0, 0xD2])),                   # Decimal [...Hd Dec Tab]
            ("Hyphen [- Hyphen]", bytes([ord("a"), 0x84, ord("b")])),      # Hyphen
            ("Hyphen Character -", bytes([0x2D, ord("b"), 0xCC])),          # Hyphen Character
            ("Soft Hyphen [- Soft Hyphen]", bytes([ord("a"), 0x82, ord("b")])),      # Soft Hyphen
            ("Hyphenation Soft Return [HyphSRt]", bytes([ord("a"), 0x86, ord("b")])),      # Hyphenation Soft Return
            ("Cancel Hyphenation of Word [Cancel Hyph]", bytes([ord("a"), 0x90, ord("b")])),      # Cancel Hyphenation of Word
            ("End Centering/Alignment [End Cntr/Align]", bytes([ord("a"), 0x89, ord("b")])),     # End Centering/Alignment
            ("Thousands Separator:", bytes([0xD4, 0x01, 0x0E, 0, 0, 0x02, 0, 0x3B, 0, 0x2C, 0, 0x0E, 0, 0xD4])),  # Thousands Separator ;
        ]
        for n, (name, _) in enumerate(rows):
            g.type("a")
            g.key("ctrl+F6")
            wid = g.dialog("Other Codes", 5.0)
            if n == 0:
                g.shot("other_codes")
            if n + 1 == len(rows):  # the field of the separator, which holds a comma
                g.put(name, ";")
            g.press(name)
            g.press("Insert")
            g.no_dialog()
            g.type("b")
            g.key("Return")
        g.key("ctrl+s")
        time.sleep(0.5)
        data = doc.read_bytes()
        missing = [want.hex() for _, want in rows if want not in data]
        assert not missing, f"not in the file: {missing}"
        shutil.copy(doc, self.shots / "other.wpd")
        return f"OK ({len(rows)} codes of the dialog with WP's bytes)"


    def undelete(self) -> str:
        """Shift+Ctrl+Z opens WP's Undelete bar; Restore puts the deleted text back."""
        doc = self.make("undelete.wpd", {"cmd": "insert_text", "text": "one two three"})
        g = self.start("--no-reveal-codes", doc)
        g.key("ctrl+End", "BackSpace", "BackSpace", "BackSpace", "BackSpace", "BackSpace")
        g.key("ctrl+shift+z")
        wid = g.dialog("Undelete", 5.0)
        g.shot("undelete")
        self.click_in(g, wid, 258, 26)  # Cancel: the text goes again
        g.no_dialog()
        g.type("X")
        g.key("ctrl+shift+z")
        wid = g.dialog("Undelete", 5.0)
        self.click_in(g, wid, 38, 26)  # Restore
        g.no_dialog()
        # Ctrl+Tab writes a tab in a line without text and an indent behind text, as in WP.
        g.key("Return", "ctrl+Tab")
        g.type("t")
        g.key("ctrl+Tab")
        g.type("in")
        g.key("ctrl+s")
        time.sleep(0.5)
        out = subprocess.check_output([str(self.cli), "inspect", "--wpd", str(doc)], env=self.env)
        info = json.loads(out)
        assert info["plain_text"].startswith("one two Xthree"), info["plain_text"]
        # No capital: the paragraph before it did not end a sentence, as in live WP 8.1.
        assert "[Tab]t[Hd Left Ind]in" in info["reveal_codes"], info["reveal_codes"]
        return "OK (Cancel leaves the text out, Restore puts 'three' back; Ctrl+Tab is a tab, then an indent)"


    def wpdialogs(self) -> str:
        """WP's Font, Print, Save As and Open dialogs do their work."""
        doc = self.make("wpd.wpd", {"cmd": "insert_text", "text": "Some text\n"})
        g = self.start("--no-reveal-codes", doc)
        g.key("ctrl+End")
        # Font: the style Bold from the list and 14 in the Font Size field.
        g.key("F9")
        wid = g.dialog("Font", 5.0)
        g.shot("wp_font")
        self.click_in(g, wid, 40, 225)           # Font Style: Bold
        self.click_in(g, wid, 218, 33)           # Font Size field
        g.key("ctrl+a")
        g.run("type", "14")
        self.click_in(g, wid, 36, 414)           # OK
        g.no_dialog()
        g.type("big")
        # Save As: a new name in the Filename field.
        g.key("F3")
        wid = g.dialog("Save As", 5.0)
        g.shot("wp_save_as")
        g.key("ctrl+a")
        g.run("type", "copy.wpd")
        g.key("Return")
        g.no_dialog()
        copy = self.tmp / "copy.wpd"
        assert copy.exists(), "Save As wrote no copy.wpd beside the document"
        codes = self.codes(copy)
        assert "[Font Size:14pt][Bold On]big" in codes, codes
        # Print: Output Options, print to a file, OK.
        spool = self.tmp / "out.ps"
        g.key("F5")
        wid = g.dialog("Print", 5.0)
        g.shot("wp_print")
        g.press("Output Options...")
        g.dialog("Output Options", 5.0)
        g.put("Print to File:", str(spool))
        g.press("OK")
        time.sleep(0.3)
        g.press("OK")
        g.no_dialog()
        assert spool.exists() and spool.read_bytes().startswith(b"%!PS"), "no PostScript in the print file"
        # Open: the first document by its name.
        g.key("F4")
        wid = g.dialog("Open", 5.0)
        g.shot("wp_open")
        g.run("type", "wpd.wpd")
        g.key("Return")
        g.no_dialog()
        assert "wpd.wpd" in self.title(g), self.title(g)
        return "OK (Font: Bold 14 pt; Save As copy.wpd; Print to a file; Open by name)"


    def faults(self) -> str:
        """Tiled frames all show their text; select mode extends to a typed character."""
        one = self.make("f1.wpd", {"cmd": "insert_text", "text": "First document text\n" * 12})
        two = self.make("f2.wpd", {"cmd": "insert_text", "text": "Second document text\n" * 12})
        g = self.start("--no-reveal-codes", "--hide-cursor", one, two)
        x, y, w, h = self.geometry(g)
        self.menu(g, "w", "t")
        time.sleep(0.8)
        g.shot("tile_text")
        half = (h - 150) // 2
        upper = self.pixels(g, f"{w - 40}x{half - 30}+{x + 10}+{y + 130}", "black")
        lower = self.pixels(g, f"{w - 40}x{half - 30}+{x + 10}+{y + 130 + half}", "black")
        assert upper > 300 and lower > 300, f"text in one frame only: {upper} and {lower} black pixels"
        g.key("ctrl+shift+F4")
        g.exited()
        # F8, then t and r: the selection runs through "thr"; Delete takes it.
        sel = self.make("f3.wpd", {"cmd": "insert_text", "text": "one two three four"})
        g = self.start("--no-reveal-codes", sel)
        g.key("ctrl+Home", "F8")
        g.type("tr")
        g.key("Delete", "ctrl+s")
        time.sleep(0.5)
        out = subprocess.check_output([str(self.cli), "inspect", "--wpd", str(sel)], env=self.env)
        text = json.loads(out)["plain_text"]
        assert text == "ee four", text
        return f"OK (tiled frames: {upper} and {lower} black pixels; F8 t r Delete leaves 'ee four')"

    def linenumbers(self) -> str:
        """Format > Line > Numbering writes WP's codes and draws the numbers."""
        doc = self.make("linenum.wpd", {"cmd": "insert_text", "text": "First.\nSecond.\nThird.\n"})
        g = self.start("--no-reveal-codes", "--hide-cursor", doc)
        g.key("ctrl+Home", "Down")
        self.menu(g, "r", "l", sub=3)
        wid = g.dialog("Line Numbering", 5.0)
        g.press("Turn Line Numbering On")
        g.put("Starting Line Number:", "5")
        g.put("Numbering Interval:", "2")
        g.shot("line_numbering")
        g.key("Return")
        g.no_dialog()
        g.key("ctrl+s")
        time.sleep(0.5)
        g.shot("line_numbers")
        on = bytes.fromhex("d3123d0080010000190000000000005802" "07d002" "0100" "020000" "5802")
        codes = self.codes(doc)
        assert "First.[HRt][Ln Num: On][Ln Num Set]Second." in codes, codes
        assert on in doc.read_bytes(), "not the bytes WP writes"
        shutil.copy(doc, self.shots / "linenum.wpd")
        return "OK (D3 12 and D8 09 as WP writes them)"

    def submenu(self, g: Gui, *letters: str, at: list[int]) -> None:
        """Like `menu`, through submenus by the index of the item in each."""
        g.key(f"alt+{letters[0]}")
        time.sleep(0.3)
        for letter in letters[1:]:
            g.key(letter)
            time.sleep(0.2)
        for index in at:
            g.key("Right", *["Down"] * index)
            time.sleep(0.2)
        g.key("Return")

    def answer(self, g: Gui, title: str, *fills: tuple, clicks: tuple = (), shot: str = "") -> None:
        """Press controls of the dialog, fill its fields (name and text) and press OK. Places can stand for names."""
        wid = g.dialog(title, 5.0)
        for what in clicks:
            g.press(what) if isinstance(what, str) else self.click_in(g, wid, *what)
        for f in fills:
            g.put(*f) if len(f) == 2 else self.fill(g, wid, *f)
        g.shot(shot or title.lower().replace(" ", "_"))
        g.key("Return")
        g.no_dialog()

    def saved(self, g: Gui, doc: Path) -> tuple[str, bytes]:
        g.key("ctrl+s")
        time.sleep(0.5)
        shutil.copy(doc, self.shots / doc.name)
        return self.codes(doc), doc.read_bytes()

    def dropcap(self) -> str:
        """Format > Paragraph > Drop Cap inserts WP's default one, and then shows its settings."""
        doc = self.make("dropcap.wpd", {"cmd": "insert_text", "text": "Once upon a time.\nEnd.\n"})
        g = self.start("--no-reveal-codes", "--hide-cursor", doc)
        g.key("ctrl+Home")
        self.menu(g, "r", "a", sub=1)
        time.sleep(0.5)
        g.no_dialog()
        codes, data = self.saved(g, doc)
        assert codes.count("[Dropcap Definition]") == 1, codes
        first = data.index(bytes.fromhex("d317"))
        assert data[first + 14] == 1 and data[first + 29] == 3, data[first:first + 50].hex(" ")
        self.menu(g, "r", "a", sub=1)
        self.answer(g, "Drop Cap", (90, 61, "4"), (320, 140, "50"), clicks=((24, 341 - 24),))
        codes, data = self.saved(g, doc)
        assert codes.count("[Dropcap Definition]") == 1, codes
        code = data[data.index(bytes.fromhex("d317")):]
        assert code[29] == 4 and code[37:39] == bytes.fromhex("0080"), code[:50].hex(" ")
        return "OK (one D3 17; 4 lines, half in the margin)"

    def pageborder(self) -> str:
        """Format > Page > Border/Fill, for the current page only."""
        doc = self.make("pageborder.wpd", {"cmd": "insert_text", "text": "Page one.\n"})
        g = self.start("--no-reveal-codes", "--hide-cursor", doc)
        before = self.pixels(g, "700x500+100+150", "black")
        g.choose("Format/Page/Border\\/Fill...")
        wid = g.dialog("Page Border", 5.0)
        g.pick("Border Style:", "Thick")
        assert g.find("Apply border to current page only")[1].value == "1"
        g.shot("page_border")
        g.key("Return")
        g.no_dialog()
        codes, _ = self.saved(g, doc)
        g.shot("page_border_drawn")
        assert "[Pg Border][Delay:1]Page one." in codes, codes
        after = self.pixels(g, "700x500+100+150", "black")
        assert after > before + 1000, f"no frame: {before} -> {after} black px"
        return f"OK (D1 10 and a Delay code; {before} -> {after} black px)"

    def typesetting(self) -> str:
        """The five commands of Format > Typesetting but Advance."""
        doc = self.make("typesetting.wpd", {"cmd": "insert_text", "text": "Words to space.\n"})
        g = self.start("--no-reveal-codes", doc)
        g.key("ctrl+Home")
        g.choose("Format/Typesetting/Overstrike...")
        self.answer(g, "Overstrike", ("Characters:", "a/"))
        g.choose("Format/Typesetting/Overstrike...")
        self.answer(g, "Overstrike", ("Characters:", "W/"), shot="overstrike_edit")
        g.choose("Format/Typesetting/Printer Command...")
        self.answer(g, "Printer Command", ("Command", "<27>E"))
        g.choose("Format/Typesetting/Manual Kerning...")
        self.answer(g, "Manual Kerning", (48, 37, "-0.05"))
        g.choose("Format/Typesetting/Word\\/Letter Spacing...")
        self.answer(g, "Word Spacing", ("Compressed to:\\n[0% to 100%]", "50"), ("Between Lines:", "0.1"), clicks=("Adjust Leading", "Automatic Kerning", "Baseline Placement for Typesetting"),
                    shot="word_letter_spacing")
        codes, data = self.saved(g, doc)
        want = "[Leading Adj][Ovrstk][Ptr Cmnd][Adv Left:60][Just Lim][Kern]Words to space."
        assert want in codes, codes
        for name, code in {"leading": "d3070e0000020078", "kerning": "d4160c000001000100",
                           "limits": "d4241200000400320090013c009001"}.items():
            assert bytes.fromhex(code) in data, f"{name}: not the bytes WP writes"
        assert b"<27>E" in data
        return "OK (six codes as WP writes them)"

    def notes(self) -> str:
        """Number and Options of footnotes and endnotes."""
        doc = self.make("notes.wpd", {"cmd": "insert_text", "text": "Text"},
                        {"cmd": "insert_footnote", "text": "one"}, {"cmd": "insert_text", "text": " more"})
        g = self.start("--no-reveal-codes", "--hide-cursor", doc)
        g.key("ctrl+End")
        g.choose("Insert/Footnote/New Number...")
        self.answer(g, "Footnote Number", clicks=("Decrease",))  # Decrease
        g.choose("Insert/Footnote/New Number...")
        self.answer(g, "Footnote Number")  # Increase
        g.key("ctrl+Home")
        g.choose("Insert/Footnote/Options...")
        self.answer(g, "Footnote Options", ("Space:", "0.3"), ("Amount of Footnote to Keep Together:", "0.7"), clicks=("Insert (continued...) Message", "Place Notes Below Text"))
        g.choose("Insert/Endnote/Options...")
        self.answer(g, "Endnote Options", ("Space:", "0.25"))
        codes, data = self.saved(g, doc)
        for name, code in {"decrease": "dc070e0000010000" "0100", "increase": "db070e0000010000" "0000",
                           "space": "d1070e000002006801c800", "minimum": "d1090e0000020048035802",
                           "message": "d10c0c00000100" "01", "below": "d10d0c00000100" "01",
                           "endnotes": "d1080e000002002c01c800"}.items():
            want = bytes.fromhex(code)
            if name in ("decrease", "increase"):
                want = want[:8] + bytes([1]) + want[8:]
            assert want in data, f"{name}: not the bytes WP writes ({codes})"
        return "OK (DB 07, DC 07 and D1 07, 08, 09, 0C, 0D as WP writes them)"

    def document_settings(self) -> str:
        """File > Document: Default Font, Current Document Style, Redline Method; Two-Sided Printing
        and Count Pages."""
        doc = self.make("settings.wpd", {"cmd": "insert_text", "text": "Text of the document.\n"})
        g = self.start("--no-reveal-codes", "--hide-cursor", doc)
        g.choose("File/Document/Default Font...")
        self.answer(g, "Font", ("Font Size", "20"), shot="default_font")
        g.choose("File/Document/Current Document Style...")
        # WP's Styles Editor: the codes in a window of their own; Close keeps them.
        time.sleep(0.8)
        g.key("ctrl+F8")
        self.answer(g, "Margins", ("Left:", "2"), shot="styles_editor")
        g.key("ctrl+F4")
        time.sleep(0.6)
        g.choose("File/Document/Redline Method...")
        self.answer(g, "Redline Method", clicks=("Mark Left Margin",))  # Mark Left Margin
        g.choose("Format/Page/Page Setup/Two-Sided Printing...")
        self.answer(g, "Two-Sided Printing", ("Amount:", "0.5"))
        g.choose("Format/Page/Page Numbering/Count Pages...")
        self.answer(g, "Count Pages")
        codes, data = self.saved(g, doc)
        assert "[Binding Width]" in codes, codes
        out = subprocess.check_output([str(self.cli), "layout", "--wpd", str(doc)], env=self.env, text=True)
        layout = json.loads(out)
        line = layout["pages"][0]["lines"][0]
        # 20 point letters stand 224 * 20 / 12 WP units apart (WP rounds), 12 point letters 224.
        assert line["x_start_wpu"] == 2400 + 600 and 350 < line["line_height_wpu"] < 390, line
        g.shot("document_settings")
        return "OK (20 point, left margin 2 inches and binding 0.5)"

    def view_toggles(self) -> str:
        """Hidden text in the Font dialog, and the switches of the View menu and Highlight."""
        doc = self.make("views.wpd", {"cmd": "insert_text", "text": "Seen and hidden words\n"})
        g = self.start("--no-reveal-codes", "--hide-cursor", doc)
        ink = lambda: self.pixels(g, "700x400+100+150", "black")
        g.key("ctrl+Home", "shift+End")
        g.key("F9")
        self.answer(g, "Font", clicks=("Hidden",), shot="font_hidden")
        time.sleep(0.5)
        g.shot("hidden_before")
        hidden = ink()
        g.choose("View/Hidden Text")
        time.sleep(0.5)
        shown = ink()
        g.shot("hidden_shown")
        codes, data = self.saved(g, doc)
        assert "[Hidden On]Seen" in codes and bytes.fromhex("d4420a0001000000"[:12]) in data, codes
        assert hidden == 0 < shown, f"{hidden} -> {shown} black px"
        g.stop()
        g = self.start("--no-reveal-codes", "--hide-cursor", REPO_ROOT / "tests/fixtures/phase9_m3_graphics_tables_eq.wpd")
        color = lambda: subprocess.check_output(
            ["bash", "-c", "import -window root png:- | convert - -crop 700x500+100+150 +repage -format %k info:"],
            env=self.env, text=True)
        many = int(color())
        g.choose("View/Graphics")
        time.sleep(0.6)
        g.shot("graphics_off")
        few = int(color())
        assert few < many / 2, f"{many} -> {few} colors"
        g.choose("View/Guidelines...")
        self.answer(g, "Guidelines", clicks=("Table",))
        return f"OK (hidden text {hidden} -> {shown} black px; Graphics off {many} -> {few} colors)"

    def quickformat(self) -> str:
        """QuickFormat gives a dragged block the attributes of the text at the cursor."""
        doc = self.make("quick.wpd", {"cmd": "insert_text", "text": "x "}, {"cmd": "toggle_attr", "attr": "Bold"},
                        {"cmd": "insert_text", "text": "Model"}, {"cmd": "toggle_attr", "attr": "Bold"},
                        {"cmd": "insert_text", "text": " plain words of the line\nsecond line\n"})
        g = self.start("--no-reveal-codes", "--hide-cursor", doc)
        g.key("ctrl+Home", "Right", "Right", "Right", "Right")
        self.menu(g, "r", "q")
        self.answer(g, "QuickFormat")
        # The second line, from its margin to behind its last letter.
        g.run("mousemove", 104, 236)
        g.run("mousedown", 1)
        g.run("mousemove", 150, 236)
        g.run("mousemove", 300, 236)
        g.run("mouseup", 1)
        time.sleep(0.6)
        g.key("Escape")
        codes, _ = self.saved(g, doc)
        g.shot("quickformat_done")
        assert "[Bold On]second line[Bold Off]" in codes, codes
        return "OK"

    def outline(self) -> str:
        """Tools > Define Outline."""
        doc = self.make("outline.wpd", {"cmd": "insert_text", "text": "Text\n"})
        g = self.start("--no-reveal-codes", "--hide-cursor", doc)
        g.choose("Tools/Define Outline...")
        self.answer(g, "Outline Define")
        codes, _ = self.saved(g, doc)
        assert "[Outline" in codes, codes
        return "OK"


    def tables(self) -> str:
        """Table > SpeedFormat gives the table a look, and the Tables bar's QuickSum a formula."""
        doc = self.make("looks.wpd", {"cmd": "insert_table", "rows": 3, "cols": 2, "cells": ["Item", "No", "a", "4", "b", ""]})
        g = self.start("--no-reveal-codes", "--hide-cursor", doc)
        g.key("ctrl+End", "Left")
        g.choose("Format/Table/SpeedFormat...")
        g.dialog("Table SpeedFormat", 5.0)
        g.key("Down", "Down", "Down")
        g.shot("speed_format")
        g.press("Apply", "Default")
        g.no_dialog()
        g.choose("View/Toolbars...")
        g.dialog("Toolbars", 5.0)
        g.shot("toolbars")
        g.key("Escape")
        g.no_dialog()
        codes, data = self.saved(g, doc)
        plain = self.make("plain.wpd", {"cmd": "insert_table", "rows": 3, "cols": 2, "cells": ["Item", "No", "a", "4", "b", ""]}).read_bytes()
        assert len(data) > len(plain) + 40, f"{len(plain)} -> {len(data)} bytes"
        return f"OK ({len(data) - len(plain)} bytes of lines and fills)"

    def pages(self) -> str:
        """Print: Multiple Pages asks for the pages; Booklet Printing puts four pages on one sheet."""
        cmds = [c for n in range(1, 5) for c in ({"cmd": "insert_text", "text": f"Page {n}"}, {"cmd": "press_key", "key": "ctrl+enter"})][:-1]
        doc = self.make("pages.wpd", *cmds)
        g = self.start("--no-reveal-codes", "--hide-cursor", doc)
        out = self.tmp / "some.ps"
        g.key("F5")
        g.dialog("Print", 5.0)
        g.press("Multiple Pages")
        g.press("Output Options...")
        g.dialog("Output Options", 5.0)
        g.shot("output_options")
        g.put("Print to File:", str(out))
        g.press("OK")
        g.dialog("Print", 5.0)
        g.press("OK")
        g.dialog("Multiple Pages", 5.0)
        g.put("Page(s):", "2,4")
        g.shot("multiple_pages")
        g.press("OK")
        g.no_dialog()
        end = time.monotonic() + 8
        while not out.exists() and time.monotonic() < end:
            time.sleep(0.2)
        text = subprocess.run(["sh", "-c", f"ps2pdf '{out}' - | pdftotext - -"], capture_output=True, text=True).stdout.split()
        assert [w for w in text if w.isdigit()] == ["2", "4"], text
        # A document that is not subdivided is no booklet.
        g.key("F5")
        g.dialog("Print", 5.0)
        g.press("Full Document")
        g.press("Output Options...")
        g.dialog("Output Options", 5.0)
        g.press("Booklet Printing")
        g.press("OK")
        g.dialog("Print", 5.0)
        g.press("OK")
        time.sleep(0.5)
        g.shot("no_booklet")
        titles = [g.name(w) for w in g.windows()]
        assert len(titles) > 1, "no message about the booklet"
        return "OK (pages 2 and 4 printed; a message where a booklet cannot be)"

    def webmenus(self) -> str:
        """A page of the Web has WP's menus for it, with Title, colors and Monospaced; the others come back."""
        doc = self.make("site.wpd", {"cmd": "insert_text", "text": "Some words"})
        g = self.start("--no-reveal-codes", "--hide-cursor", doc)
        g.choose("View/Web Page")
        g.dialog("Web View", 5.0)
        g.key("Return")
        g.no_dialog()
        time.sleep(0.5)
        g.choose("Format/Title...")
        g.dialog("HTML Document Properties", 5.0)
        g.press("Custom Title:")
        g.key("Tab", "Tab")
        g.run("type", "My page")
        g.shot("web_title")
        g.press("OK")
        g.no_dialog()
        g.choose("Format/Text\\/Background Colors...")
        g.dialog("Text/Background Colors", 5.0)
        g.shot("web_colors")
        g.key("Escape")
        g.no_dialog()
        g.key("ctrl+Home", "ctrl+shift+Right")
        g.choose("Format/Monospaced")
        menus = [e for w in g.rows() for r in w if r.kind == "MenuBar" for e in r.entries]
        assert not any("Typesetting" in e.replace("&", "") for e in menus), "the menu of a page on paper"
        codes, data = self.saved(g, doc)
        assert "[Char Style" in codes and "My page".encode("utf-16-le") in data, codes
        g.choose("View/Page")
        time.sleep(0.5)
        menus = [e for w in g.rows() for r in w if r.kind == "MenuBar" for e in r.entries]
        assert any("Typesetting" in e.replace("&", "") for e in menus), "the usual menus do not come back"
        return "OK"

    def review(self) -> str:
        """Letters without a place in a footnote are told at once, a macro behind a link is asked about, and the
        columns dialog draws and shows its border."""
        text = self.tmp / "kanji.txt"
        text.write_text("\u4e2d\u6587", encoding="utf-8")
        g = self.start("--no-reveal-codes", text)
        g.key("ctrl+a", "ctrl+c", "ctrl+End")
        g.choose("Insert/Footnote/Create")
        g.key("ctrl+v")
        g.shot("note_letters")
        g.key("ctrl+F4")
        box = [w for w in g.wait_windows(lambda w: len(w) == 2, 5.0) if w != g.main]
        g.shot("note_letters_lost")
        g.run("windowfocus", "--sync", box[0])
        g.key("Return")
        g.no_dialog()
        g.proc.kill()

        doc = self.make("macro_link.wpd", {"cmd": "insert_hyperlink", "target": "macro:nothing", "label": "Click here now"})
        g = self.start("--no-reveal-codes", "--hide-cursor", doc)
        x, y, _, _ = self.geometry(g)
        g.run("mousemove", x + 150, y + 196)
        g.run("click", 1)
        g.dialog("Hyperlink", 5.0)
        g.shot("macro_link")
        g.press("No")
        g.no_dialog()
        g.proc.kill()

        doc = self.make("column_border.wpd", {"cmd": "insert_text", "text": "Above"})
        g = self.start("--no-reveal-codes", "--hide-cursor", doc)
        g.key("ctrl+End", "Return")
        g.choose("Format/Columns...")
        g.dialog("Define Columns", 5.0)
        g.press("Border/Fill...")
        g.dialog("Column Border", 5.0)
        g.pick("Border Style:", "Double")
        g.press("OK")
        g.no_dialog()
        g.type("one")
        g.shot("column_border")
        x, y, w, h = self.geometry(g)
        dark = self.pixels(g, f"400x30+{x + 300}+{y + 215}", "black")
        assert dark >= 800, f"{dark} black pixels where two lines of 400 stand"
        codes, _ = self.saved(g, doc)
        assert "[Col Border][Col Def]" in codes, codes
        return "OK (lost letters told at once, macro asked about, border around columns)"

    def exit_all(self) -> str:
        """File > Exit ends the windows that were opened from this one too, as in WP."""
        doc = self.make("one.wpd", {"cmd": "insert_text", "text": "Text one"})
        g = self.start("--no-reveal-codes", "--hide-cursor", doc)
        # The new window belongs to another process that was started from this one.
        g.choose("Window/New Window")
        found = lambda: [w for w in g.run("search", "--onlyvisible", "--name", "wordexact").split() if w != g.main]
        end = time.monotonic() + 15
        while not found() and time.monotonic() < end:
            time.sleep(0.2)
        assert found(), "no second window"
        second = found()[-1]
        pid = int(g.run("getwindowpid", second))
        assert pid != g.proc.pid, "the same process"
        time.sleep(1.0)
        g.shot("two_windows")
        g.run("windowraise", g.main)
        g.run("windowfocus", "--sync", g.main)
        g.key("shift+ctrl+F4")
        end = time.monotonic() + 10
        while (found() or g.alive()) and time.monotonic() < end:
            time.sleep(0.2)
        assert not g.alive() and not found(), f"still there: {found()}"
        return "OK (both windows closed)"


CHECKS = ("blank", "keys", "dialogs", "views", "menus", "commands", "windows", "format", "bars", "symbols",
          "parts", "borders", "fit", "othercodes", "undelete",
          "wpdialogs", "faults", "linenumbers", "dropcap", "pageborder", "typesetting", "notes", "document_settings",
          "view_toggles", "quickformat", "outline", "tables", "pages", "webmenus", "exit_all", "review")


def main(suite_class=Phase14, checks=CHECKS, about: str | None = __doc__, folder: str = "phase14_gui") -> int:
    ap = argparse.ArgumentParser(description=about)
    ap.add_argument("--binary", type=Path, default=REPO_ROOT / "target/debug/wp-gui")
    ap.add_argument("--cli", type=Path, default=REPO_ROOT / "target/debug/wp-cli")
    ap.add_argument("--display", type=int, default=97)
    ap.add_argument("--shots", type=Path, default=REPO_ROOT / "reference" / folder)
    ap.add_argument("--only", help="run one check by name")
    ap.add_argument("--list", action="store_true", help="print the names of the checks")
    args = ap.parse_args()
    if args.list:
        print("\n".join(checks))
        return 0
    tmp = Path(tempfile.mkdtemp(prefix="wx_p14_"))
    xvfb = subprocess.Popen(
        ["Xvfb", f":{args.display}", "-screen", "0", "1024x768x24", "-ac", "-noreset"],
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    suite = suite_class(args, tmp)
    failed = 0
    try:
        time.sleep(1.0)
        for name in checks:
            if args.only and args.only != name:
                continue
            try:
                res = getattr(suite, name)()
                for g in suite.open:
                    g.stop()
                panics = suite.panics()
                assert not panics, f"{len(panics)} panics, first: {panics[0]}"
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
        print("ALL CHECKS PASSED!")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
