#!/usr/bin/env python3
"""Drive the real wp-gui in Xvfb through selections, editing on the page and the View menu.

The cases are the ones seen in live WP 8.1 (docs/re/39-editing-selections.md). Every check edits with
mouse and keys, saves, and reads the codes of the file.
"""

from __future__ import annotations

import copy
import re
import subprocess
import sys
import time
from pathlib import Path
from types import SimpleNamespace

import test_phase14_gui_xvfb as P


class Editing(P.Phase14):
    def table(self, name: str) -> Path:
        cells = [f"{c}{r}" for r in (1, 2, 3) for c in "abc"]
        return self.make(name, {"cmd": "insert_text", "text": "Before\n"},
                         {"cmd": "insert_table", "cols": 3, "rows": 3, "cells": cells},
                         {"cmd": "move_cursor", "direction": "doc_end"}, {"cmd": "insert_text", "text": "After\n"})

    def cell(self, col: int, row: int) -> tuple[int, int]:
        """A place in the middle of a cell, in the window."""
        return self.cells[row - 1][col - 1]

    def find_cells(self, g: P.Gui, doc: Path) -> None:
        """Where the cells stand: from the layout of wp-cli and the left upper corner of the page."""
        from PIL import Image
        x, y, w, _ = self.geometry(g)
        shot = self.shots / "page.png"
        subprocess.run(["import", "-window", "root", str(shot)], env=self.env, check=True)
        image = Image.open(shot).convert("L")
        # The lines of the table: rows and columns that are black over a long way.
        px = image.load()
        rows = [v for v in range(y + 100, image.height - 120)
                if sum(px[u, v] < 40 for u in range(x + 150, x + 500, 3)) > 110]
        rows = [v for i, v in enumerate(rows) if i == 0 or v - rows[i - 1] > 3]
        assert len(rows) == 4, f"rows of the table: {rows}"
        mid = (rows[0] + rows[1]) // 2 - 9
        cols = [u for u in range(x + 20, x + w - 20) if sum(px[u, v] < 40 for v in range(rows[0], rows[3])) > 80]
        cols = [u for i, u in enumerate(cols) if i == 0 or u - cols[i - 1] > 3]
        assert len(cols) == 4, f"columns of the table: {cols} at {mid}"
        self.lines = (cols, rows)
        self.cells = [[((cols[c] + cols[c + 1]) // 2, (rows[r] + rows[r + 1]) // 2) for c in range(3)] for r in range(3)]

    def drag(self, g: P.Gui, a: tuple[int, int], b: tuple[int, int]) -> None:
        g.run("mousemove", a[0], a[1])
        time.sleep(0.1)
        g.run("mousedown", 1)
        for i in range(1, 6):
            g.run("mousemove", a[0] + (b[0] - a[0]) * i // 5, a[1] + (b[1] - a[1]) * i // 5)
            time.sleep(0.05)
        g.run("mouseup", 1)
        time.sleep(0.3)

    def click(self, g: P.Gui, x: int, y: int, times: int = 1) -> None:
        g.run("mousemove", x, y)
        time.sleep(0.6)
        g.run("click", "--repeat", times, "--delay", 60, 1)
        time.sleep(0.3)

    def selectcells(self) -> str:
        """Cells with mouse and keys; Delete, Cut, Copy and Paste with WP's dialogs; Undo."""
        doc = self.table("cells.wpd")
        g = self.start("--no-reveal-codes", "--hide-cursor", doc)
        self.find_cells(g, doc)
        before = self.saved(g, doc)[0]
        # Part of the table: Delete empties the cells without a question.
        self.drag(g, self.cell(2, 2), self.cell(3, 3))
        g.shot("cells_selected")
        g.key("Delete")
        assert self.texts(g, doc) == ["a1 b1 c1", "a2  ", "a3  "], self.texts(g, doc)
        g.key("ctrl+z")
        assert self.saved(g, doc)[0] == before, "Undo"
        # A whole row: WP asks.
        self.drag(g, self.cell(1, 2), self.cell(3, 2))
        g.key("Delete")
        wid = g.dialog("Delete", 5.0)
        g.shot("delete_row")
        g.key("Return")
        g.no_dialog()
        assert self.texts(g, doc) == ["a1 b1 c1", "a3 b3 c3"], self.texts(g, doc)
        g.key("ctrl+z")
        # A copied row goes above the one of the cursor.
        self.drag(g, self.cell(1, 1), self.cell(2, 1))
        g.key("ctrl+c")
        wid = g.dialog("Table Cut/Copy", 5.0)
        self.click_in(g, wid, 20, 57)
        g.shot("cut_copy")
        g.key("Return")
        g.no_dialog()
        self.click(g, *self.cell(2, 3))
        g.key("ctrl+v")
        got = self.texts(g, doc)
        assert got == ["a1 b1 c1", "a2 b2 c2", "a1 b1 c1", "a3 b3 c3"], got
        g.key("ctrl+z")
        # Near its upper side a double click takes the column; Bold belongs to the cells.
        cols, rows = self.lines
        self.click(g, self.cell(1, 1)[0], rows[0] + 4, 2)
        g.shot("column_selected")
        g.key("F6")
        self.click(g, *self.cell(3, 3))
        data = self.saved(g, doc)[1]
        bold = bytes.fromhex("8401000000100000 84".replace(" ", ""))
        assert data.count(bold) == 3 and b"\xf2\x0c\xf2" not in data, f"{data.count(bold)} bold cells"
        g.key("ctrl+z")
        # Edit > Select > Table, and leaving only its text.
        self.submenu(g, "e", "l", at=[6])
        g.key("Delete")
        wid = g.dialog("Delete Table", 5.0)
        self.click_in(g, wid, 20, 85)
        g.shot("delete_table")
        g.key("Return")
        g.no_dialog()
        codes, _ = self.saved(g, doc)
        text = self.text(doc)
        assert "Tbl" not in codes and "a1\tb1\tc1\na2\tb2\tc2" in text, f"{codes} {text!r}"
        return "OK"

    def texts(self, g: P.Gui, doc: Path) -> list[str]:
        """The table of the saved file, row by row."""
        self.saved(g, doc)
        subprocess.check_output([str(self.cli), "convert", "--in", str(doc), "--out", str(self.tmp / "t.html")],
                                      env=self.env, text=True)
        html = (self.tmp / "t.html").read_text()
        rows = re.findall(r"<tr.*?</tr>", html, re.S)
        strip = lambda cell: re.sub(r"<[^>]*>|\s|&nbsp;", "", cell)
        return [" ".join(strip(c) for c in re.findall(r"<t[dh].*?</t[dh]>", r, re.S)) for r in rows]

    def selectlines(self) -> str:
        """Rectangle and Tabular Column."""
        text = "abcdefghijkl\nABCDEFGHIJKL\n012345678901\nxy\n"
        doc = self.make("lines.wpd", {"cmd": "insert_font_face", "family": "Courier 10cpi"},
                        {"cmd": "insert_text", "text": text})
        g = self.start("--no-reveal-codes", "--hide-cursor", doc)
        g.key("ctrl+Home", "Right", "Right", "shift+Down", "shift+Down", "shift+Right", "shift+Right", "shift+Right")
        self.submenu(g, "e", "l", at=[5])
        g.shot("rectangle")
        g.key("ctrl+x")
        self.saved(g, doc)
        assert self.text(doc) == "abfghijkl\nABFGHIJKL\n015678901\nxy\n", repr(self.text(doc))
        g.key("ctrl+End", "Up", "End", "ctrl+v")
        self.saved(g, doc)
        want = "abfghijkl\nABFGHIJKL\n015678901\nxycde\n  CDE\n  234"
        assert self.text(doc) == want, repr(self.text(doc))
        g.key("ctrl+z", "ctrl+z")
        self.saved(g, doc)
        assert self.text(doc) == text, repr(self.text(doc))
        return "OK"

    def find_text(self, g: P.Gui, lowest: bool = False) -> tuple[int, int]:
        """The first (or last) row of the page with letters: a place inside its first word."""
        from PIL import Image
        x, y, w, h = self.geometry(g)
        shot = self.shots / "page.png"
        subprocess.run(["import", "-window", "root", str(shot)], env=self.env, check=True)
        px = Image.open(shot).convert("L").load()
        rows = [v for v in range(y + 110, y + h - 60) if sum(px[u, v] < 60 for u in range(x + 100, x + 220)) > 4]
        groups = [[rows[0]]]
        for v in rows[1:]:
            groups[-1].append(v) if v - groups[-1][-1] < 3 else groups.append([v])
        self.rows = [(x + 120, sum(r) // len(r)) for r in groups]
        return self.rows[-1 if lowest else 0]

    def onpage(self) -> str:
        """A header, a note and a text box edited with a click where they stand; a click in the text ends it."""
        doc = self.make("onpage.wpd",
                        {"cmd": "insert_header_footer", "kind": "header_a", "text": "Header here", "occurrence": "all"},
                        {"cmd": "insert_text", "text": "Body of the text.\nSecond line."},
                        {"cmd": "insert_footnote", "text": "Footnote"})
        g = self.start("--no-reveal-codes", "--hide-cursor", doc)
        self.find_text(g)
        header, body = self.rows[0], self.rows[1]
        self.click(g, *header)
        assert "Header A" in self.title(g), self.title(g)
        g.key("Home")
        g.type("My ")
        g.shot("header_on_page")
        assert self.find_text(g)[1] == header[1] and len(self.rows) >= 3, "the text of the page stays in view"
        # Save keeps the header open and writes the whole document.
        g.key("ctrl+s")
        assert "Header A" in self.title(g), self.title(g)
        assert "Body of the text." in self.text(doc), self.text(doc)
        self.click(g, *body)
        assert "Header" not in self.title(g), self.title(g)
        g.key("Home")
        g.type("The ")
        g.key("ctrl+s")
        out = subprocess.check_output([str(self.cli), "inspect", "--wpd", str(doc), "--parts"], env=self.env, text=True)
        assert "My Header here" in out, out[-500:]
        assert "The Body of the text." in self.text(doc), self.text(doc)
        # Insert > Footnote > Create types at the foot of the page; File > Close comes back.
        self.menu(g, "i", "f", sub=0)
        assert "Footnote" in self.title(g), self.title(g)
        g.type("second note")
        g.shot("note_on_page")
        g.key("ctrl+F4")
        assert "Footnote" not in self.title(g) and "onpage" in self.title(g), self.title(g)
        g.key("ctrl+z")
        g.key("ctrl+s")
        out = subprocess.check_output([str(self.cli), "inspect", "--wpd", str(doc), "--parts"], env=self.env, text=True)
        assert "second note" not in out, "one Undo takes the visit back"
        return "OK"

    def toolbars(self) -> str:
        """View > Toolbars shows WP's bars; their buttons work; the bars come back with the next start."""
        doc = self.make("bars.wpd", {"cmd": "insert_text", "text": "Some words here"})
        g = self.start("--no-reveal-codes", doc)
        before = self.pixels(g, "800x700+0+0", "white")
        self.menu(g, "v", "t")
        wid = g.dialog("Toolbars", 5.0)
        for y in (106, 120):  # Font, Format
            self.click_in(g, wid, 16, y)
        g.shot("toolbars_dialog")
        g.key("Return")
        g.no_dialog()
        g.shot("toolbars")
        prefs = next(self.home.rglob("*.ini")).read_text()
        assert "toolbars = Font, Format" in prefs, prefs[:900]
        assert self.pixels(g, "800x700+0+0", "white") < before, "the bars take room from the page"
        x, y, _, _ = self.geometry(g)
        # Format: Bold, behind the size.
        g.key("ctrl+a")
        self.click(g, x + 78, y + 26 + 30 + 30 + 15)
        assert "[Bold On]" in self.saved(g, doc)[0], self.saved(g, doc)[0]
        g.stop()
        g = self.start("--no-reveal-codes", doc)
        g.shot("toolbars_again")
        assert self.pixels(g, "800x700+0+0", "white") < before - 30000, "the bars are there again"
        g.stop()
        next(self.home.rglob("*.ini")).unlink()
        return "OK"

    def shadow(self) -> str:
        """The shadow cursor shows where a click in empty space will put the cursor, and the click writes
        what takes it there; View > Shadow Cursor switches it off."""
        doc = self.make("shadow.wpd", {"cmd": "insert_text", "text": "First line"})
        g = self.start("--no-reveal-codes", doc)
        x0, y0 = self.find_text(g)  # 20 pixels behind the left side of the window
        blue = lambda: self.pixels(g, "800x480+0+150", "#0000FF")
        g.run("mousemove", 1000, 700)
        time.sleep(0.4)
        assert blue() == 0, "the mouse is outside"
        # The middle of the page: the margins are 650 pixels apart.
        from PIL import Image
        px = Image.open(self.shots / "page.png").convert("RGB").load()
        left = next(u for u in range(10, 400) if sum(px[u, v] == (204, 204, 204) for v in range(y0 + 40, y0 + 90)) > 40)
        g.run("mousemove", left + 320, y0 + 80)
        g.run("mousemove", left + 324, y0 + 81)
        time.sleep(0.4)
        g.shot("shadow_cursor")
        assert 40 < blue() < 150, blue()
        g.run("click", 1)
        g.type("middle")
        codes, _ = self.saved(g, doc)
        assert codes.count("[HRt]") == 4 and "[Hd Center on Marg]" in codes, codes
        assert blue() == 0, "typing takes it off the screen"
        self.menu(g, "v", "w")
        g.run("mousemove", left + 400, y0 + 150)
        time.sleep(0.4)
        assert blue() == 0
        self.click(g, left + 400, y0 + 150)
        g.type("!")
        assert self.saved(g, doc)[0].count("[HRt]") == 4
        return "OK"

    def repeat(self) -> str:
        """Edit > Repeat Next Action with a command of a menu, and Paste Special."""
        doc = self.make("repeat.wpd", {"cmd": "insert_text", "text": "ab"})
        g = self.start("--no-reveal-codes", doc)
        g.key("ctrl+Home", "shift+End", "F6", "ctrl+a", "ctrl+c", "End")
        g.choose("Edit/Repeat Next Action...")
        g.dialog("Repeat", 5.0)
        g.key("Return")
        g.no_dialog()
        g.choose("Edit/Paste")
        time.sleep(0.5)
        self.saved(g, doc)
        assert self.text(doc) == " ".join(["ab"] * 9), self.text(doc)
        # The text without its codes.
        g.key("End")
        g.choose("Edit/Paste Special...")
        wid = g.dialog("Paste Special", 5.0)
        g.press("Unformatted Text Only")
        g.shot("paste_special")
        g.key("Return")
        g.no_dialog()
        time.sleep(0.4)
        codes, _ = self.saved(g, doc)
        assert codes.endswith("[Bold Off] ab"), codes
        return "OK"

    def quickcorrect(self) -> str:
        """What is typed becomes lists, lines, dashes, ordinals and quotation marks, as in WP; the four
        pages of Tools > QuickCorrect switch that."""
        doc = self.make("quick.wpd", {"cmd": "insert_text", "text": ""})
        g = self.start("--no-reveal-codes", doc)
        g.run("type", "--delay", "40", '*')
        g.key("Tab")
        g.type("one")
        g.key("Return")
        g.type("two")
        g.key("Return", "Tab")
        g.type("sub")
        g.key("Return", "BackSpace")
        g.type("1.")
        g.key("Tab")
        g.type("first")
        g.key("Return")
        g.type("second")
        g.key("Return", "BackSpace")
        g.run("type", "--delay", "40", "--", "====")
        g.key("Return")
        g.run("type", "--delay", "40", "--", "\"The 3rd\" -- www.x.org ")
        g.shot("quick_typed")
        codes, _ = self.saved(g, doc)
        # As live WP 8.1 wrote them: the tab in front of `1.` stays, now behind the number.
        for part in ("[Graph Line", "\u201cThe 3[Suprscpt On]rd[Suprscpt Off]\u201d \u2013 [Hypertext",
                     "[Para Style][Tab]\u25cf[Hd Left Ind]sub", "].[Hd Left Ind][Tab]First", "].[Hd Left Ind]Second"):
            assert part in codes, (part, codes)
        g.choose("Tools/QuickCorrect...")
        wid = g.dialog("QuickCorrect", 5.0)
        g.shot("quick_1")
        for n, page in enumerate(("QuickLinks", "Format-As-You-Go", "SmartQuotes"), 2):
            g.press(page, "Radio")
            time.sleep(0.3)
            g.shot(f"quick_{n}")
        g.press("Use double quotation marks as you type")  # no double quotation marks
        g.key("Return")
        g.no_dialog()
        g.type(chr(34) + "x")
        assert '"x' in self.text_after(g, doc), self.text(doc)
        return "OK"

    def text_after(self, g, doc) -> str:
        self.saved(g, doc)
        return self.text(doc)

    def webpage(self) -> str:
        """View > Web Page: the warning, the gray ground, lines as wide as the window, the codes in the file, and
        the way back."""
        doc = self.make("web.wpd", {"cmd": "insert_text", "text": "First line.\n" + "words " * 30 + "\nlast"})
        g = self.start("--no-reveal-codes", "--hide-cursor", doc)
        x, y, w, h = self.geometry(g)
        page = f"{w - 40}x{h - 220}+{x + 10}+{y + 120}"
        self.menu(g, "v", "b")
        g.dialog("Web View", 5.0)
        g.shot("web_warning")
        g.key("Escape")
        g.no_dialog()
        assert self.pixels(g, page, "#C0C0C0") < 1000, "No leaves the view as it is"
        self.menu(g, "v", "b")
        g.dialog("Web View", 5.0)
        g.key("Return")
        g.no_dialog()
        time.sleep(0.5)
        g.shot("web_page")
        gray = self.pixels(g, page, "#C0C0C0")
        assert gray > 100000, f"{gray} gray pixels"
        codes, data = self.saved(g, doc)
        assert codes.startswith("[Open Style: InitialStyle][Top Mar:0.25\"][Bot Mar:0.25\"][Para Border]"), codes
        self.menu(g, "v", "p")
        time.sleep(0.5)
        assert self.pixels(g, page, "#C0C0C0") < 1000, "Page view"
        codes, _ = self.saved(g, doc)
        assert "Para Border" not in codes, codes
        return "OK"

    def windows(self) -> str:
        """Window > New Window opens a window of its own, and what is copied in one is pasted in the other
        with its codes."""
        doc = self.make("windows.wpd", {"cmd": "insert_text", "text": "bold"})
        self.env["XDG_RUNTIME_DIR"] = str(self.home)  # where the windows share the clipboard
        g = self.start("--no-reveal-codes", doc)
        g.key("ctrl+Home", "shift+End", "F6", "ctrl+a", "ctrl+c")
        main = lambda: [w for w in g.run("search", "--onlyvisible", "--name", "wordexact").split()]
        before = main()
        self.menu(g, "w", "n")
        for _ in range(60):
            new = [w for w in main() if w not in before]
            if new:
                break
            time.sleep(0.2)
        assert new, "no second window"
        try:
            time.sleep(1.0)
            other = copy.copy(g)
            other.main = new[0]
            other.proc = SimpleNamespace(pid=int(g.run("getwindowpid", new[0])))
            g.run("windowraise", new[0])
            other.type("x ")
            other.key("ctrl+v")
            time.sleep(0.6)
            g.shot("second_window")
            out = self.home / "second.wpd"
            other.key("F3")
            other.dialog("Save As", 5.0)
            other.key("ctrl+a")
            g.run("type", "--delay", "20", str(out))
            other.key("Return")
            time.sleep(1.0)
            codes = self.codes(out)
            assert "X [Bold On]bold[Bold Off]" in codes, codes
        finally:
            # A QuickTip can be open beside the window, which is no dialog.
            g.run("windowfocus", "--sync", new[0])
            other.key("shift+ctrl+F4")
            time.sleep(0.8)
        assert main() == before, "the first window is still there, the other is closed"
        return "OK"


CHECKS = ("selectcells", "selectlines", "onpage", "toolbars", "shadow", "repeat", "quickcorrect", "webpage", "windows")

if __name__ == "__main__":
    sys.exit(P.main(Editing, CHECKS))
