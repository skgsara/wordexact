#!/usr/bin/env python3
"""Use the File menu of the real wp-gui in Xvfb: the file dialog and its menus, the formats and the
password of Save As, ExpressDocs, Version Control, spreadsheets, the web page, mail, remote files
and the printer queue. What WP 8.1 does with each is in docs/re/41-file-menu.md.

Nothing is sent, printed or fetched: small scripts stand in for `xdg-email`, `scp`, `lp`, `lpstat`
and `cancel`, and write down what they were called with.
"""

from __future__ import annotations

import argparse
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
import traceback
from pathlib import Path

from test_phase14_gui_xvfb import Phase14
from test_safe_saving_xvfb import REPO_ROOT, Gui

MENUS = REPO_ROOT / "crates/wp-gui/src/menus.rs"
SHEETS = REPO_ROOT / "tests/exchange"


def menu_steps(path: str) -> list[int]:
    """How many times Down leads to each part of a menu path."""
    entries = re.findall(r'add\(\s*"([^"]+)"', MENUS.read_text())
    plain = [e.replace("\\\\/", "\x01").replace("&&", "\x02").replace("&", "").replace("\x02", "&") for e in entries]
    want, steps = path.replace("\\/", "\x01").split("/"), []
    for depth in range(1, len(want)):
        level = []
        for p in plain:
            parts = p.split("/")
            if parts[:depth] == want[:depth] and len(parts) > depth and parts[depth] not in level:
                level.append(parts[depth])
        steps.append(level.index(want[depth]))
    return steps


class FileMenu(Phase14):
    def __init__(self, args: argparse.Namespace, tmp: Path):
        super().__init__(args, tmp)
        self.calls = tmp / "calls"
        bin_dir = tmp / "bin"
        bin_dir.mkdir()
        remote = tmp / "remote"
        remote.mkdir()
        scripts = {
            "xdg-email": "",
            "cancel": "",
            "lp": f"cat > '{tmp}/printed.ps'",
            "lpr": "cat > /dev/null",
            "lpstat": 'case "$1" in -o) echo "office-12 ann 1024 Fri Jan 1 2027";; -p) echo "printer office is idle.";; -d) echo "system default destination: office";; esac',
            # host:/path is a file of the directory "remote"
            "scp": f'for a; do from=$to; to=$a; done\nf() {{ case "$1" in *:*) echo "{remote}/$(basename "$1")";; *) echo "$1";; esac; }}\ncp "$(f "$from")" "$(f "$to")"',
        }
        for name, body in scripts.items():
            p = bin_dir / name
            p.write_text(f'#!/bin/sh\n{{ printf "%s" "{name}"; for a; do printf "|%s" "$a"; done; echo; }} >> "{self.calls}"\n{body}\n')
            p.chmod(0o755)
        self.remote = remote
        self.env["PATH"] = f"{bin_dir}:{self.env['PATH']}"

    def called(self, name: str) -> str:
        """The last call of one of the small scripts."""
        for _ in range(30):
            lines = self.calls.read_text().split("\n" + name + "|") if self.calls.exists() else []
            if self.calls.exists() and (len(lines) > 1 or self.calls.read_text().startswith(name + "|")):
                return lines[-1]
            time.sleep(0.1)
        raise AssertionError(f"{name} was not called: {self.calls.read_text() if self.calls.exists() else ''}")

    def item(self, g: Gui, path: str) -> None:
        """Choose a menu item with the arrow keys."""
        g.run("windowfocus", "--sync", g.main)
        g.key(f"alt+{path[0].lower()}")
        steps = menu_steps(path)
        for i, n in enumerate(steps):
            if i:
                g.run("key", "Right")
                time.sleep(0.2)
            for _ in range(n + (i == 0)):
                g.run("key", "Down")
                time.sleep(0.04)
        time.sleep(0.2)
        g.shot("menu")
        g.key("Return")
        time.sleep(0.3)

    def quiet(self, g: Gui) -> None:
        """No dialog, and no tip of a button under the pointer either."""
        g.run("mousemove", 1000, 750)
        g.no_dialog()

    def error(self, g: Gui) -> None:
        g.run("mousemove", 1000, 750)
        self.answer_error(g)

    def write(self, g: Gui, text: str) -> None:
        g.run("type", "--delay", "15", "--", text)
        time.sleep(0.2)

    def field(self, g: Gui, wid: str, x: int, y: int, text: str) -> None:
        self.click_in(g, wid, x, y)
        g.key("ctrl+a")
        self.write(g, text)

    def text_doc(self, name: str, text: str) -> Path:
        return self.make(name, {"cmd": "insert_text", "text": text})

    # ------------------------------------------------------------------ checks

    def formats(self) -> str:
        """Save As in other formats, by the list and by the name, and with a password."""
        doc = self.text_doc("start.wpd", "Hello formats\n")
        g = self.start("--no-reveal-codes", doc)
        done = []
        # The name decides.
        for name, magic in (("a.docx", b"PK"), ("a.rtf", b"{\\rtf"), ("a.html", b"<!DOCTYPE"), ("a.wp5", None)):
            g.key("F3")
            wid = g.dialog("Save As", 5.0)
            g.key("ctrl+a")
            self.write(g, name)
            if magic is None:
                g.shot("save_as")
                g.pick("File Format:", "WordPerfect 5.1/5.2")
                g.shot("save_as_51")
                g.press("OK")
            else:
                g.key("Return")
            self.quiet(g)
            data = (self.tmp / name).read_bytes()
            assert data.startswith(magic or b"\xffWPC") and (magic or data[10:12] == b"\0\1"), (name, data[:16])
            assert "Hello formats" in self.text(self.tmp / name)
            done.append(name)
        # Save with Password.
        g.key("F3")
        wid = g.dialog("Save As", 5.0)
        g.key("ctrl+a")
        self.write(g, "secret.wpd")
        g.press("Save with Password")
        g.shot("save_as_password")
        g.press("OK")
        g.dialog("Password Protection", 5.0)
        self.write(g, "KEY")
        g.key("Return")
        self.quiet(g)
        data = (self.tmp / "secret.wpd").read_bytes()
        assert b"Hello" not in data and data[12:14] != b"\0\0", data[:16]
        return f"OK ({', '.join(done)}, secret.wpd with a password)"

    def manager(self) -> str:
        """The menus of the file dialog: copy, move, delete, a new directory, search, viewer."""
        work = self.tmp / "work"
        work.mkdir()
        shutil.copy(self.text_doc("x.wpd", "A needle in hay\n"), work / "a.wpd")
        shutil.copy(self.text_doc("y.wpd", "Only straw\n"), work / "b.wpd")
        g = self.start("--no-reveal-codes", work / "a.wpd")
        self.item(g, "File/File Manager...")
        wid = g.dialog("File Manager", 5.0)
        g.shot("file_manager")

        def files_menu(steps: int) -> None:
            g.run("windowfocus", "--sync", wid)
            self.click_in(g, wid, 20, 13)
            for _ in range(steps + 1):
                g.run("key", "Down")
                time.sleep(0.05)
            g.key("Return")

        def choose(row: int) -> None:
            self.click_in(g, wid, 60, 118 + 14 * row)

        choose(0)
        files_menu(1)  # Copy
        g.dialog("Copy", 5.0)
        g.shot("copy")
        g.key("ctrl+a")
        self.write(g, "c.wpd")
        g.key("Return")
        time.sleep(0.4)
        assert (work / "c.wpd").read_bytes() == (work / "a.wpd").read_bytes()
        choose(2)
        files_menu(0)  # Move/Rename onto b.wpd: asks, and No leaves both
        g.dialog("Move/Rename", 5.0)
        g.key("ctrl+a")
        self.write(g, "b.wpd")
        g.key("Return")
        g.dialog("Confirm Replace", 5.0)
        g.key("Return")
        time.sleep(0.4)
        assert (work / "c.wpd").exists() and "straw" in self.text(work / "b.wpd"), "No must leave both files"
        files_menu(0)
        g.dialog("Move/Rename", 5.0)
        g.key("ctrl+a")
        self.write(g, "d.wpd")
        g.key("Return")
        time.sleep(0.4)
        assert (work / "d.wpd").exists() and not (work / "c.wpd").exists()
        choose(2)
        files_menu(2)  # Delete
        g.dialog("Delete", 5.0)
        g.shot("delete")
        g.key("alt+y")
        time.sleep(0.4)
        assert sorted(p.name for p in work.iterdir()) == ["a.wpd", "b.wpd"]
        choose(0)
        files_menu(3)  # Change Mode
        mode = g.dialog("Change Mode", 5.0)
        g.shot("change_mode")
        self.click_in(g, mode, 92, 82)  # Group: Write
        self.click_in(g, mode, 34, 173)
        time.sleep(0.4)
        assert (work / "a.wpd").stat().st_mode & 0o020, oct((work / "a.wpd").stat().st_mode)
        choose(0)
        self.click_in(g, wid, 280, 345)  # View...
        g.dialog("Viewer", 5.0)
        g.shot("viewer")
        g.key("Escape")
        # QuickFinder over the directory.
        g.run("windowfocus", "--sync", wid)
        self.click_in(g, wid, 458, 345)
        found = g.dialog("QuickFinder", 5.0)
        self.field(g, found, 200, 45, "needle")
        g.key("Return")
        time.sleep(0.6)
        g.shot("quickfinder")
        self.click_in(g, found, 60, 152)
        self.click_in(g, found, 54, 394)  # Open
        self.quiet(g)
        assert "a.wpd" in self.title(g), self.title(g)
        return "OK (Copy, Move/Rename, Delete, Change Mode, View, QuickFinder)"

    def express(self) -> str:
        """ExpressDocs: Personal Info at the first use, the list, the questions, the document."""
        g = self.start("--no-reveal-codes")
        self.item(g, "File/ExpressDocs...")
        wid = g.dialog("Personal Info", 5.0)
        for i, value in enumerate(("Ann Writer", "Editor", "Test Company", "12 Main Street", "Town", "555-1", "555-2")):
            self.field(g, wid, 200, 21 + 26 * i, value)
        g.shot("personal_info")
        g.key("Return")
        wid = g.dialog("ExpressDocs", 5.0)
        g.shot("express_docs")
        self.click_in(g, wid, 100, 32 + 3 * 15)  # the fourth: a letter
        g.shot("express_docs_letter")
        self.click_in(g, wid, 40, 310)
        asked = []
        for _ in range(12):
            names = [g.name(w) for w in g.windows() if w != g.main]
            if not names:
                break
            g.dialog(names[0], 5.0)
            if not asked:
                g.shot("express_prompt")
            asked.append(names[0])
            self.write(g, f"Answer{len(asked)}")
            g.key("Return")
            time.sleep(0.2)
        self.quiet(g)
        g.shot("express_done")
        out = self.tmp / "letter.wpd"
        g.key("F3")
        g.dialog("Save As", 5.0)
        g.key("ctrl+a")
        self.write(g, str(out))
        g.key("Return")
        self.quiet(g)
        text = self.text(out)
        assert asked and "Answer1" in text and "Ann Writer" in text and "*BEGIN*" not in text, (asked, text)
        ini = (self.home / ".wprc" / "wordexact.ini").read_text()
        assert "personal_name = Ann Writer" in ini, ini
        return f"OK ({len(asked)} questions answered)"

    def versions(self) -> str:
        """Version Control: Save Current twice, Retrieve Current as a new document and in place."""
        doc = self.text_doc("versioned.wpd", "State one\n")
        g = self.start("--no-reveal-codes", doc)
        self.item(g, "File/Version Control/Save Current...")
        g.dialog("Version Control Save Current", 5.0)
        g.shot("version_first")
        g.key("Return")
        self.quiet(g)
        one = doc.read_bytes()
        g.type("two ")
        self.item(g, "File/Version Control/Save Current...")
        g.dialog("Version Control Save", 5.0)
        g.shot("version_next")
        g.key("Return")
        self.quiet(g)
        two = doc.read_bytes()
        assert one != two, "Save Current saves the document"
        files = list((self.home / ".wprc" / "versions").iterdir())
        assert len(files) == 1 and files[0].name.startswith("$") and files[0].suffix == ".cv", files
        g.type("three ")
        g.key("ctrl+s")
        time.sleep(0.4)
        three = doc.read_bytes()
        self.item(g, "File/Version Control/Retrieve Current...")
        wid = g.dialog("Version Control Retrieve", 5.0)
        self.click_in(g, wid, 100, 48)  # the second in the list is version 1
        g.shot("version_retrieve")
        self.click_in(g, wid, 46, 226)
        g.dialog("Version Control", 5.0)
        g.key("alt+y")
        time.sleep(0.8)
        self.quiet(g)
        assert doc.read_bytes() == one, "the file must be version 1 again"
        # The state that was in the file is kept.
        script = json.dumps({"cmd": "list_versions", "file": str(files[0])})
        out = subprocess.run([str(self.cli), "json"], input=script, capture_output=True, text=True, env=self.env).stdout
        kept = json.loads(out.splitlines()[0])["versions"]
        assert len(kept) == 3 and kept[2]["permanent"] and kept[2]["bytes"] == len(three), kept
        return "OK (two versions, version 1 back in place, the state before it kept)"

    def versions_dirty(self) -> str:
        """Retrieve Current with changes in the window: saved on the way, they become a version too."""
        doc = self.text_doc("dirty.wpd", "State one\n")
        g = self.start("--no-reveal-codes", doc)
        self.item(g, "File/Version Control/Save Current...")
        g.dialog("Version Control Save Current", 5.0)
        g.key("Return")
        self.quiet(g)
        one = doc.read_bytes()
        g.type("unsaved ")
        self.item(g, "File/Version Control/Retrieve Current...")
        wid = g.dialog("Version Control Retrieve", 5.0)
        self.click_in(g, wid, 100, 34)
        self.click_in(g, wid, 46, 226)
        g.dialog("Version Control", 5.0)
        g.key("alt+y")
        g.dialog("WordPerfect", 5.0)
        g.shot("version_unsaved")
        g.key("Return")  # Save
        time.sleep(0.8)
        self.quiet(g)
        assert doc.read_bytes() == one, "the file must be version 1 again"
        files = [f for f in (self.home / ".wprc" / "versions").iterdir() if "dirty" in f.name]
        script = json.dumps({"cmd": "retrieve_version", "file": str(files[0]), "number": 2}) + '\n{"cmd": "dump_reveal_codes"}'
        out = subprocess.run([str(self.cli), "json"], input=script, capture_output=True, text=True, env=self.env).stdout
        assert "Unsaved" in out, out  # QuickCorrect makes the capital
        return "OK (the text saved on the way is a version)"

    def letters(self) -> str:
        """Letters WordPerfect's format has no place for: a question before they become question marks."""
        text = self.tmp / "letters.txt"
        text.write_text("Plain \u4e2d\u6587 and \U0001f600.\n", encoding="utf-8")
        g = self.start("--no-reveal-codes", text)
        g.key("F3")
        g.dialog("Save As", 5.0)
        g.put("Filename/Current Selection:", str(self.tmp / "letters.wpd"))
        g.pick("File Format:", "WordPerfect 6.x/7/8")
        g.press("OK")
        g.dialog("Save", 5.0)
        g.shot("lost_letters")
        g.press("Cancel")
        self.quiet(g)
        assert not (self.tmp / "letters.wpd").exists(), "saved without an answer"
        g.key("F3")
        g.dialog("Save As", 5.0)
        g.put("Filename/Current Selection:", str(self.tmp / "letters.wpd"))
        g.pick("File Format:", "WordPerfect 6.x/7/8")
        g.press("OK")
        g.dialog("Save", 5.0)
        g.press("Save As...")
        g.dialog("Save As", 5.0)
        g.put("Filename/Current Selection:", str(self.tmp / "letters.rtf"))
        g.pick("File Format:", "Rich Text Format (RTF)")
        g.press("OK")
        self.quiet(g)
        assert "\u4e2d\u6587" in self.text(self.tmp / "letters.rtf")
        assert not (self.tmp / "letters.wpd").exists()
        return "OK (Cancel saves nothing, another format keeps the letters)"

    def font_options(self) -> str:
        """Underline Options and Initial Font in the Font dialog, and File Info of ExpressDocs."""
        doc = self.text_doc("under.wpd", "One two three\n")
        g = self.start("--no-reveal-codes", doc)
        g.key("ctrl+Home", "shift+End")
        g.key("F9")
        wid = g.dialog("Font", 5.0)
        g.press("Spaces")  # off
        g.press("Tabs")  # on
        g.press("Initial Font...")
        time.sleep(0.5)
        inner = next(w for w in g.windows() if w != wid and g.name(w) == "Font")
        self.field(g, inner, 218, 33, "20")
        g.shot("font_initial")
        g.press("OK")
        time.sleep(0.3)
        g.shot("font_options")
        g.press("OK")
        self.quiet(g)
        codes, _ = self.saved(g, doc)
        text = codes.index("One two three")
        assert codes.count("[Undrln Space") == 2 and codes.count("[Undrln Tab") == 2, codes
        assert codes.index("[Undrln Space") < text < codes.rindex("[Undrln Space"), codes
        layout = subprocess.run([str(self.cli), "layout", "--wpd", str(doc)], capture_output=True, text=True, env=self.env).stdout
        line = json.loads(layout)["lines"][0]
        assert line["line_height_wpu"] > 340, line
        g.stop()
        # File Info changes the description of a template of the user.
        mine = self.home / ".wprc" / "templates"
        mine.mkdir(parents=True, exist_ok=True)
        script = json.dumps({"cmd": "open_template", "file": "memo.wpt"}) + "\n" + json.dumps({"cmd": "save_wpd", "path": str(mine / "aa.wpt")})
        subprocess.run([str(self.cli), "json"], input=script, capture_output=True, text=True, env=self.env, check=True)
        g = self.start("--no-reveal-codes")
        self.item(g, "File/ExpressDocs...")
        g.dialog("Personal Info", 5.0)
        g.key("Escape")
        wid = g.dialog("ExpressDocs", 5.0)
        g.key("End")
        for _ in range(12):
            g.run("key", "Up")
        g.run("key", "Down", "Down", "Down", "Down", "Down", "Down")
        g.shot("express_file_info")
        self.click_in(g, wid, 429, 37)
        g.dialog("File Info", 5.0)
        g.shot("file_info")
        g.key("Escape")
        g.dialog("ExpressDocs", 5.0)
        g.key("Escape")
        self.quiet(g)
        return "OK (codes around the selection, a new initial font, File Info)"

    def sheets(self) -> str:
        """Insert > Spreadsheet/Database: import, link, edit, update, options."""
        doc = self.text_doc("sheets.wpd", "Before\n")
        data = self.tmp / "data.csv"
        data.write_text("Item,Count\nPens,12\n")
        shutil.copy(SHEETS / "sheet.xlsx", self.tmp)
        g = self.start("--no-reveal-codes", doc)
        g.key("ctrl+End")
        self.item(g, "Insert/Spreadsheet\\/Database/Create Link...")
        wid = g.dialog("Create Spreadsheet Link", 5.0)
        self.field(g, wid, 180, 91, str(data))
        g.key("Tab")
        time.sleep(0.5)
        g.shot("sheet_link")
        self.click_in(g, wid, 36, 274)
        self.quiet(g)
        codes, _ = self.saved(g, doc)
        assert codes.count("[Link]") == 2 and "Pens" in codes and "[Tbl Def" in codes, codes
        # The file changes; only Update reads it again.
        data.write_text("Item,Count\nPens,99\n")
        self.item(g, "Insert/Spreadsheet\\/Database/Update...")
        g.dialog("Update", 5.0)
        g.key("Return")
        time.sleep(0.4)
        self.quiet(g)
        red = self.pixels(g, "40x200+70+200", "#C80000")
        assert red >= 18, f"{red} red pixels: no icons where the link begins and ends"
        codes, _ = self.saved(g, doc)
        assert "99" in codes and "]12[" not in codes, codes
        # Edit Link: another file and range, as text.
        self.item(g, "Insert/Spreadsheet\\/Database/Edit Link...")
        wid = g.dialog("Edit Spreadsheet Link", 5.0)
        g.shot("sheet_edit")
        self.field(g, wid, 180, 91, str(self.tmp / "sheet.xlsx"))
        g.key("Tab")
        time.sleep(0.5)
        self.field(g, wid, 180, 227, "Figures")
        self.click_in(g, wid, 36, 274)
        self.quiet(g)
        codes, _ = self.saved(g, doc)
        assert "25.6%" in codes and "Pens" not in codes and codes.count("[Link]") == 2, codes
        g.shot("sheet_done")
        # Options are kept; opening reads the link then.
        self.item(g, "Insert/Spreadsheet\\/Database/Options...")
        wid = g.dialog("Spreadsheet Link Options", 5.0)
        g.shot("sheet_options")
        self.click_in(g, wid, 20, 21)
        g.key("Return")
        self.quiet(g)
        assert "links_on_open = true" in (self.home / ".wprc" / "wordexact.ini").read_text()
        return "OK (Create Link, Update, Edit Link, Options)"

    def web(self) -> str:
        """Internet Publisher and Send to > HTML; Format as Web Document."""
        doc = self.make("web.wpd", {"cmd": "insert_text", "text": "Page text\n"})
        g = self.start("--no-reveal-codes", doc)
        self.item(g, "File/Internet Publisher...")
        wid = g.dialog("Internet Publisher", 5.0)
        g.shot("internet_publisher")
        self.click_in(g, wid, 90, 134)  # Publish to HTML...
        g.dialog("Publish to HTML", 5.0)
        g.shot("publish_to_html")
        g.key("Return")
        time.sleep(0.5)
        page = self.tmp / "web.html"
        assert page.exists() and "Page text" in page.read_text(), list(self.tmp.iterdir())
        self.item(g, "File/Send to/HTML...")
        g.dialog("Publish to HTML", 5.0)
        g.key("Return")
        g.dialog("Publish to HTML", 5.0)  # the question whether to replace it
        g.key("Return")  # No
        self.quiet(g)
        return "OK (web.html)"

    def mail(self) -> str:
        """Send to > Mail: the message goes to the mail program, which sends it or not."""
        doc = self.text_doc("mail.wpd", "For you\n")
        g = self.start("--no-reveal-codes", doc)
        self.item(g, "File/Send to/Mail...")
        g.dialog("Send Mail", 5.0)
        g.key("Return")  # attach the document
        time.sleep(0.4)
        wid = g.dialog("Send Mail", 5.0)
        self.field(g, wid, 130, 19, "bob@example.com")
        self.field(g, wid, 200, 150, "See the file")
        g.shot("send_mail")
        assert not self.calls.exists(), "nothing may start before OK"
        self.click_in(g, wid, 36, 330)
        self.quiet(g)
        call = self.called("xdg-email")
        assert f"--attach|{doc}" in call and "bob@example.com" in call and "See the file" in call, call
        return "OK (xdg-email got address, text and file)"

    def remote_files(self) -> str:
        """Remote Save and Remote Open copy with scp."""
        doc = self.text_doc("near.wpd", "From afar\n")
        g = self.start("--no-reveal-codes", doc)
        self.item(g, "File/Remote Save...")
        wid = g.dialog("Remote Save", 5.0)
        self.field(g, wid, 200, 19, "host.example")
        self.field(g, wid, 200, 45, "/srv/far.wpd")
        g.shot("remote_save")
        g.key("Return")
        time.sleep(0.6)
        self.quiet(g)
        assert "From afar" in self.text(self.remote / "far.wpd")
        assert "-B" in self.called("scp") and "host.example:/srv/far.wpd" in self.called("scp")
        self.item(g, "File/Remote Open...")
        wid = g.dialog("Remote Open", 5.0)
        self.field(g, wid, 200, 45, "/srv/far.wpd")
        g.shot("remote_open")
        g.key("Return")
        time.sleep(0.8)
        self.quiet(g)
        g.shot("remote_opened")
        out = self.tmp / "fetched.wpd"
        g.key("F3")
        g.dialog("Save As", 5.0)
        g.key("ctrl+a")
        self.write(g, str(out))
        g.key("Return")
        self.quiet(g)
        assert "From afar" in self.text(out)
        # A wrong host is refused before anything runs.
        self.item(g, "File/Remote Open...")
        wid = g.dialog("Remote Open", 5.0)
        self.field(g, wid, 200, 19, "-oProxyCommand=x")
        before = self.calls.read_text()
        self.field(g, wid, 200, 45, "/x")
        g.key("Return")
        self.error(g)
        assert self.calls.read_text() == before
        return "OK (scp both ways, a wrong host refused)"

    def printing(self) -> str:
        """Print Document prints at once; Printer Control lists and cancels jobs; Print File(s)."""
        doc = self.text_doc("print.wpd", "On paper\n")
        g = self.start("--no-reveal-codes", doc)
        self.item(g, "File/Print Document")
        time.sleep(0.8)
        self.quiet(g)
        self.called("lp")
        # Document on Disk: a file that stays closed.
        other = self.text_doc("other.wpd", "Another paper\n")
        before = self.calls.read_text().count("lp|")
        g.key("F5")
        wid = g.dialog("Print", 5.0)
        g.press("Document on Disk")
        g.shot("print")
        g.press("OK")
        ask = g.dialog("Document on Disk", 5.0)
        self.write(g, str(other))
        g.shot("document_on_disk")
        g.press("OK")
        time.sleep(0.8)
        self.quiet(g)
        assert self.calls.read_text().count("lp|") == before + 1, self.calls.read_text()
        assert "print.wpd" in self.title(g), "the other file must stay closed"
        # Selected Text into a file: only that.
        g.key("ctrl+Home", "F8", "ctrl+Right")
        g.key("F5")
        wid = g.dialog("Print", 5.0)
        g.press("Selected Text")
        g.press("Output Options...")
        opt = g.dialog("Output Options", 5.0)
        g.shot("output_options")
        g.put("Print to File:", str(self.tmp / "sel.ps"))
        g.press("OK")
        time.sleep(0.3)
        g.press("OK")
        time.sleep(0.8)
        self.quiet(g)
        ps = (self.tmp / "sel.ps").read_bytes()
        assert ps.startswith(b"%!PS"), ps[:20]
        plain = subprocess.run(["sh", "-c", f"ps2pdf '{self.tmp}/sel.ps' - | pdftotext - -"], capture_output=True, text=True).stdout
        assert "On" in plain and "paper" not in plain, plain
        self.item(g, "File/Printer Control...")
        wid = g.dialog("Printer Control", 5.0)
        g.shot("printer_control")
        self.click_in(g, wid, 100, 126)
        self.click_in(g, wid, 60, 308)  # Cancel Job
        time.sleep(0.5)
        g.dialog("Printer Control", 5.0)
        g.key("Escape")
        self.quiet(g)
        assert "office-12" in self.called("cancel")
        # With a note open on the page all of the document is printed, the new note with it.
        g.key("ctrl+End")
        self.item(g, "Insert/Footnote/Create")
        assert "Footnote" in self.title(g), self.title(g)
        g.type("Small print")
        self.item(g, "File/Print Document")
        time.sleep(0.8)
        self.quiet(g)
        assert "Footnote" not in self.title(g), self.title(g)
        whole = subprocess.run(["sh", "-c", f"ps2pdf '{self.tmp}/printed.ps' - | pdftotext - -"], capture_output=True, text=True).stdout
        # Where pdftotext breaks the lines depends on the fonts of the machine.
        words = " ".join(whole.split())
        assert "On paper" in words and "Small print" in words, whole
        return "OK (lp, lpstat and cancel were called)"

    def dialogs_seen(self) -> str:
        """The dialogs that only keep settings."""
        g = self.start("--no-reveal-codes")
        self.item(g, "File/Version Control/Preferences...")
        g.dialog("Version Control Preferences", 5.0)
        g.shot("version_preferences")
        self.item_escape(g)
        self.item(g, "File/Remote Window...")
        g.dialog("Remote Display", 5.0)
        g.shot("remote_display")
        self.item_escape(g)
        self.item(g, "Insert/Spreadsheet\\/Database/Edit Link...")
        self.error(g)  # Unable to find spreadsheet link
        self.item(g, "File/Version Control/Retrieve Current...")
        self.error(g)
        return "OK"

    def item_escape(self, g: Gui) -> None:
        g.key("Escape")
        self.quiet(g)


CHECKS = ("formats", "letters", "manager", "express", "versions", "versions_dirty", "font_options", "sheets", "web", "mail", "remote_files", "printing", "dialogs_seen")


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--binary", type=Path, default=REPO_ROOT / "target/debug/wp-gui")
    ap.add_argument("--cli", type=Path, default=REPO_ROOT / "target/debug/wp-cli")
    ap.add_argument("--display", type=int, default=98)
    ap.add_argument("--shots", type=Path, default=REPO_ROOT / "reference" / "file_menu_gui")
    ap.add_argument("--only", help="run one check by name")
    ap.add_argument("--list", action="store_true", help="print the names of the checks")
    args = ap.parse_args()
    if args.list:
        print("\n".join(CHECKS))
        return 0
    xvfb = subprocess.Popen(["Xvfb", f":{args.display}", "-screen", "0", "1024x768x24", "-ac", "-noreset"],
                            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    failed = 0
    try:
        time.sleep(1.0)
        for name in CHECKS:
            if args.only and args.only != name:
                continue
            tmp = Path(tempfile.mkdtemp(prefix="wx_file_")).resolve()
            suite = FileMenu(args, tmp)
            try:
                res = getattr(suite, name)()
                for g in suite.open:
                    g.stop()
                panics = suite.panics()
                assert not panics, f"{len(panics)} panics, first: {panics[0]}"
                print(f"[{name}] {res}", flush=True)
            except Exception as e:  # report every check, not only the first failure
                failed += 1
                if suite.open:
                    suite.open[-1].shot(f"{name}_FAILED")
                print(f"[{name}] FAILED: {type(e).__name__}: {e}\n{traceback.format_exc()}", *suite.panics(), flush=True)
            finally:
                for g in suite.open:
                    g.stop()
                shutil.rmtree(tmp, ignore_errors=True)
    finally:
        xvfb.terminate()
        xvfb.wait()
    if not failed and not args.only:
        print("ALL FILE MENU CHECKS PASSED")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
