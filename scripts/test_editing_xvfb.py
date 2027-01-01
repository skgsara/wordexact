#!/usr/bin/env python3
"""Drive the real wp-gui in Xvfb through selections, editing on the page and the View menu.

The cases are the ones seen in live WP 8.1 (docs/re/39-editing-selections.md). Every check edits with
mouse and keys, saves, and reads the codes of the file.
"""

from __future__ import annotations

import re
import subprocess
import sys
import time
from pathlib import Path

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


CHECKS = ("selectcells", "selectlines", "onpage")

if __name__ == "__main__":
    sys.exit(P.main(Editing, CHECKS))
