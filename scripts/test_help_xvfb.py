#!/usr/bin/env python3
"""Use the Help menu of the real wp-gui in Xvfb: the pages, their links and search, F1 and the
Help button in dialogs, PerfectExpert, and the question before Online Help opens a browser. Also
what happens with files named at the start that need a password or are not there.

What WP 8.1 does with each is in docs/re/35-help.md.
"""

from __future__ import annotations

import argparse
import shutil
import subprocess
import sys
import tempfile
import time
import traceback
from pathlib import Path

from test_phase14_gui_xvfb import Phase14
from test_safe_saving_xvfb import REPO_ROOT, Gui


class Help(Phase14):
    def open_menu(self, g: Gui, letter: str) -> None:
        """Choose an item of the Help menu by its letter; WP and wordexact have it at the right."""
        x, y, w, _ = self.geometry(g)
        g.run("mousemove", x + w - 25, y + 13, "click", 1)
        time.sleep(0.5)
        g.key(letter)

    def titled(self, g: Gui, title: str) -> str:
        """Wait until a window has this title."""
        g.wait_windows(lambda w: any(title in g.name(x) for x in w), 5.0)
        return next(x for x in g.windows() if title in g.name(x))

    def pages(self) -> str:
        doc = self.doc("pages.wpd")
        g = self.start("--no-reveal-codes", doc)
        g.key("F1")
        wid = self.titled(g, "wordexact Help - Contents")
        # As a window manager does with a new window.
        g.run("windowfocus", "--sync", wid)
        # The first link, First steps.
        g.shot("contents")
        for y in range(150, 330, 8):
            self.click_in(g, wid, 50, y)
            time.sleep(0.15)
            if "Contents" not in g.name(wid):
                break
        first = g.name(wid)
        assert "First steps" in first, first
        self.click_in(g, wid, 274, 19)  # Back
        self.titled(g, "Help - Contents")
        # The document can be edited while the window is open.
        g.type("typed ")
        g.key("ctrl+s")
        time.sleep(0.5)
        codes = self.codes(doc)
        assert "Typed [Bold On]Hello" in codes, codes  # with the capital of QuickCorrect
        g.run("windowfocus", "--sync", wid)
        g.key("Escape")
        g.no_dialog()
        return "OK (F1, a link, Back; typing goes on beside it)"

    def search(self) -> str:
        g = self.start("--no-reveal-codes", self.doc("search.wpd"))
        self.open_menu(g, "s")
        g.dialog("Search", 5.0)
        g.run("type", "--delay", "30", "waterm")
        time.sleep(0.3)
        g.shot("search")
        g.key("Return")
        self.titled(g, "Help - Watermark")
        wid = next(x for x in g.windows() if "Help" in g.name(x))
        g.run("windowfocus", "--sync", wid)
        g.key("Escape")
        g.no_dialog()
        # Find Topics looks into the text.
        self.open_menu(g, "s")
        dlg = g.dialog("Search", 5.0)
        g.run("type", "--delay", "30", "USPS nothing")
        self.click_in(g, dlg, 165, 316)
        time.sleep(0.4)
        g.shot("no_topics")
        g.key("Return")
        assert g.dialog("Search", 2.0), "Go To closed the dialog without a topic"
        g.key("ctrl+a")
        g.run("type", "--delay", "30", "postal bar code")
        self.click_in(g, dlg, 165, 316)
        time.sleep(0.4)
        g.key("Return")
        self.titled(g, "Help - Envelopes and labels")
        return "OK (a keyword by its start, and a word in the text)"

    def dialogs(self) -> str:
        g = self.start("--no-reveal-codes", self.doc("dialogs.wpd"))
        rows = [("F9", "Font", "Font"), ("ctrl+F8", "Margins", "Page setup"), ("F12", "Create Table", "Tables"),
                ("shift+F9", "Merge", "Merge"), ("ctrl+F1", "Spell", "Spelling and words")]
        for key, title, page in rows:
            g.key(key)
            dlg = g.dialog(title, 5.0)
            g.key("F1")
            wid = self.titled(g, f"Help - {page}")
            g.run("windowfocus", "--sync", wid)
            g.key("Escape")
            g.wait_windows(lambda w: wid not in w, 5.0)
            assert dlg in g.windows(), f"{title} closed with its help"
            g.run("windowfocus", "--sync", dlg)
            g.key("Escape")
            g.no_dialog()
        # The Help button of WP's Print dialog.
        g.key("F5")
        dlg = g.dialog("Print", 5.0)
        self.click_in(g, dlg, 300, 322)
        self.titled(g, "Help - Print and export")
        g.shot("print_help")
        return f"OK (F1 in {len(rows)} dialogs, and a Help button)"

    def expert(self) -> str:
        doc = self.doc("expert.wpd")
        g = self.start("--no-reveal-codes", doc)
        g.key("ctrl+End")
        self.open_menu(g, "e")
        panel = self.titled(g, "PerfectExpert")
        time.sleep(0.4)
        g.shot("expert")
        # Set Up the Document > Change Justification > Center, as in WP.
        self.click_in(g, panel, 90, 123)
        time.sleep(0.4)
        g.shot("expert_set_up")
        self.click_in(g, panel, 90, 155)
        time.sleep(0.4)
        g.key("Down", "Down", "Return")
        time.sleep(0.4)
        g.type("more")
        g.key("ctrl+s")
        time.sleep(0.5)
        codes = self.codes(doc)
        assert "[Just:Center]" in codes and "More" in codes, codes  # a new sentence
        # Home, then Finish > Save as New File: the dialog opens from the panel.
        self.click_in(g, panel, 110, 16)
        time.sleep(0.4)
        self.click_in(g, panel, 90, 253)
        time.sleep(0.4)
        self.click_in(g, panel, 90, 123)
        g.dialog("Save As", 5.0)
        g.key("Escape")
        g.wait_windows(lambda w: sorted(w) == sorted([g.main, panel]), 5.0)
        # The command again closes the panel.
        g.run("windowfocus", "--sync", g.main)
        self.open_menu(g, "e")
        g.no_dialog()
        return "OK (pages, a list, a command on the document, a dialog, closed by the same command)"

    def online(self) -> str:
        # A stand-in for the browser notes what it is asked to open.
        bin_dir, said = self.tmp / "bin", self.tmp / "opened"
        bin_dir.mkdir()
        (bin_dir / "xdg-open").write_text(f'#!/bin/sh\necho "$@" >>"{said}"\n')
        (bin_dir / "xdg-open").chmod(0o755)
        self.env["PATH"] = f"{bin_dir}:{self.env['PATH']}"
        g = self.start("--no-reveal-codes", self.doc("online.wpd"))
        self.open_menu(g, "o")
        g.dialog("Online Help", 5.0)
        g.shot("online")
        g.key("Escape")
        g.no_dialog()
        time.sleep(0.3)
        assert not said.exists(), "the browser was started without a yes"
        self.open_menu(g, "o")
        g.dialog("Online Help", 5.0)
        g.key("alt+o")
        g.no_dialog()
        time.sleep(0.5)
        assert said.read_text().split() == ["https://github.com/skgsara/wordexact"], said.read_text()
        return "OK (asks first, then opens the project's page)"

    def start_files(self) -> str:
        """Files named at the start that cannot be opened at once, as from a file manager."""
        plain, locked = self.doc("plain.wpd"), self.tmp / "locked.wpd"
        subprocess.check_output([str(self.cli), "convert", "--in", str(plain), "--out", str(locked),
                                 "--encrypt-password", "sesame"], env=self.env)
        g = self.start("--no-reveal-codes", locked)
        g.dialog("Password", 5.0)
        g.run("type", "--delay", "30", "sesame")
        g.key("Return")
        self.titled(g, "locked.wpd")
        g = self.start("--no-reveal-codes", self.tmp / "not_there.wpd", plain)
        g.shot("not_there")
        others = [w for w in g.windows() if w != g.main]
        assert others, "no message about the missing file"
        g.run("windowfocus", "--sync", others[0])
        g.key("Return")
        g.no_dialog()
        g.key("alt+w")
        g.shot("window_menu")
        g.key("Escape")
        got = subprocess.run([str(self.gui), "--dump-canvas", str(self.tmp / "x.png"), str(self.tmp / "not_there.wpd")],
                             env=self.env, capture_output=True, text=True)
        assert got.returncode == 1 and "not_there" in got.stderr, got
        return "OK (a password is asked for, a missing file is reported in the window, and ends a test option)"


    def windows_come_and_go(self) -> str:
        """F1 inside the help's own Search, and the end of the program with help windows open."""
        g = self.start("--no-reveal-codes", self.doc("life.wpd"))
        g.key("F1")
        wid = self.titled(g, "wordexact Help - Contents")
        self.click_in(g, wid, 120, 19)  # Search, from the button of the window itself
        dlg = self.titled(g, "Search")
        g.key("F1")
        time.sleep(0.6)
        g.shot("help_of_search")
        assert g.proc.poll() is None, "F1 in the Search window ended the program"
        # Close what stands in front, then choose a topic.
        for w in [w for w in g.windows() if w not in (g.main, wid, dlg)]:
            g.run("windowfocus", "--sync", w)
            g.key("Escape")
        g.run("windowfocus", "--sync", dlg)
        g.run("type", "--delay", "30", "waterm")
        g.key("Return")
        time.sleep(0.6)
        g.shot("topic_after_help")
        assert g.proc.poll() is None, "the program ended"
        helps = [w for w in g.windows() if "Help - Watermark" in g.name(w)]
        assert helps, f"no topic: {[g.name(w) for w in g.windows()]}"
        # Shift+Ctrl+F4 ends the program although its help and the panel are open.
        g.run("windowraise", g.main, "windowfocus", "--sync", g.main)
        self.open_menu(g, "e")
        self.titled(g, "PerfectExpert")
        g.run("windowfocus", "--sync", g.main)
        g.key("ctrl+shift+F4")
        g.run("keyup", "F4", "shift", "ctrl")
        assert g.proc.wait(5) == 0, g.proc.returncode
        return "OK (F1 in Search, a topic after it, the end of the program with windows open)"


CHECKS = ("pages", "search", "dialogs", "expert", "online", "start_files", "windows_come_and_go")


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--binary", type=Path, default=REPO_ROOT / "target/debug/wp-gui")
    ap.add_argument("--cli", type=Path, default=REPO_ROOT / "target/debug/wp-cli")
    ap.add_argument("--display", type=int, default=98)
    ap.add_argument("--shots", type=Path, default=REPO_ROOT / "reference" / "help_gui")
    ap.add_argument("--only", help="run one check by name")
    ap.add_argument("--list", action="store_true", help="print the names of the checks")
    args = ap.parse_args()
    if args.list:
        print("\n".join(CHECKS))
        return 0
    tmp = Path(tempfile.mkdtemp(prefix="wx_help_"))
    xvfb = subprocess.Popen(["Xvfb", f":{args.display}", "-screen", "0", "1280x860x24", "-ac", "-noreset"],
                            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    suite = Help(args, tmp)
    failed = 0
    try:
        time.sleep(1.0)
        for name in CHECKS:
            if args.only and args.only != name:
                continue
            try:
                res = getattr(suite, name)()
                panics = suite.panics()
                assert not panics, f"{len(panics)} panics, first: {panics[0]}"
                print(f"[{name}] {res}", flush=True)
            except Exception as e:  # report every check, not only the first failure
                failed += 1
                step = [f.lineno for f in traceback.extract_tb(e.__traceback__) if f.filename == __file__]
                ends = [g.proc.poll() for g in suite.open]
                print(f"[{name}] FAILED at line {step}: {type(e).__name__}: {e} (exit codes {ends})", flush=True)
            finally:
                for g in suite.open:
                    g.stop()
                suite.open.clear()
    finally:
        xvfb.terminate()
        xvfb.wait()
        shutil.rmtree(tmp, ignore_errors=True)
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
