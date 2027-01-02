#!/usr/bin/env python3
"""Drive the real wp-gui in Xvfb through the ways a save can go wrong.

Checks: Return at the unsaved-changes prompt saves; Escape keeps the document open; a full disk
leaves the old file intact and the document open; a file open in two windows is read-only in the second, and
Save replaces what another program wrote;
preferences saved in their usual place are used at the next start; Save on a WP 5.1 file asks for the format;
Original Document Backup; Timed Backup + `kill -9` + recovery; no recovery files after a clean
exit. The full-disk check mounts a tiny tmpfs and is skipped when not root.
"""

from __future__ import annotations

import argparse
import json
import os
import shutil
import signal
import subprocess
import sys
import tempfile
import time
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
FIXTURE = REPO_ROOT / "tests" / "fixtures" / "minimal_hello.wpd"
WP51 = bytes([0xFF]) + b"WPC" + bytes([16, 0, 0, 0, 1, 10, 0, 1, 0, 0, 0, 0]) + b"Legacy text"


class Gui:
    def __init__(self, t: "Suite", *args: str):
        self.env = t.env
        self.shots = t.shots
        self.proc = subprocess.Popen([str(t.gui), "--reveal-codes", *map(str, args)], env=t.env)
        self.main = self.wait_windows(lambda w: any("wordexact" in self.name(x) for x in w))
        self.main = next(x for x in self.main if "wordexact" in self.name(x))
        time.sleep(0.8)

    def run(self, *a: str) -> str:
        return subprocess.run(
            ["xdotool", *map(str, a)], env=self.env, capture_output=True, text=True
        ).stdout

    def name(self, wid: str) -> str:
        return self.run("getwindowname", wid).strip()

    def windows(self) -> list[str]:
        return self.run("search", "--onlyvisible", "--pid", str(self.proc.pid)).split()

    def wait_windows(self, ok, timeout: float = 10.0) -> list[str]:
        end = time.monotonic() + timeout
        while time.monotonic() < end:
            w = self.windows()
            if ok(w):
                return w
            time.sleep(0.1)
        self.shot("FAILED")
        raise AssertionError(f"timed out; windows: {[self.name(x) for x in self.windows()]}")

    def dialog(self, title: str, timeout: float = 10.0) -> str:
        w = self.wait_windows(lambda w: any(title in self.name(x) for x in w), timeout)
        wid = next(x for x in w if title in self.name(x))
        self.run("windowfocus", "--sync", wid)
        time.sleep(0.3)
        return wid

    def no_dialog(self) -> None:
        self.wait_windows(lambda w: w == [self.main], 5.0)
        self.run("windowfocus", "--sync", self.main)
        time.sleep(0.2)

    def key(self, *keys: str) -> None:
        for k in keys:
            self.run("key", "--clearmodifiers", k)
            time.sleep(0.3)

    def type(self, text: str) -> None:
        self.run("windowfocus", "--sync", self.main)
        self.run("type", "--delay", "20", text)
        time.sleep(0.4)

    def shot(self, name: str) -> None:
        subprocess.run(["import", "-window", "root", str(self.shots / f"{name}.png")], env=self.env)

    def exited(self, timeout: float = 5.0) -> int:
        return self.proc.wait(timeout)

    def alive(self) -> bool:
        return self.proc.poll() is None

    def stop(self) -> None:
        if self.alive():
            self.proc.kill()
            self.proc.wait()


class Suite:
    def __init__(self, args: argparse.Namespace, tmp: Path):
        self.gui = args.binary.resolve()
        self.cli = args.cli.resolve()
        self.tmp = tmp
        self.shots = args.shots
        self.shots.mkdir(parents=True, exist_ok=True)
        self.home = tmp / "home"
        self.home.mkdir()
        self.backups = self.home / ".wprc" / "backup"
        self.env = dict(os.environ, DISPLAY=f":{args.display}", HOME=str(self.home))
        self.open: list[Gui] = []

    def start(self, *args) -> Gui:
        g = Gui(self, *args)
        self.open.append(g)
        return g

    def doc(self, name: str) -> Path:
        p = self.tmp / name
        shutil.copyfile(FIXTURE, p)
        return p

    def make_doc(self, path: Path, size: int) -> None:
        """Write a plain document whose file is just below `size` bytes."""
        n = size - 700
        while True:
            script = self.tmp / "make.jsonl"
            cmds = [
                {"cmd": "insert_text", "text": ("filler text " * 1000)[:n]},
                {"cmd": "save_wpd", "path": str(path)},
            ]
            script.write_text("".join(json.dumps(c) + "\n" for c in cmds))
            subprocess.check_output([str(self.cli), "json", "--script", str(script)], env=self.env)
            got = path.stat().st_size
            if size - 40 <= got <= size:
                return
            n += size - 20 - got

    def text(self, path: Path) -> str:
        script = self.tmp / "read.jsonl"
        script.write_text(json.dumps({"cmd": "import_file", "path": str(path)}) + "\n")
        out = subprocess.check_output(
            [str(self.cli), "json", "--script", str(script)], text=True, env=self.env
        )
        reply = json.loads(out.splitlines()[0])
        assert reply["ok"], reply
        return reply["plain_text"]

    def recovery_files(self) -> list[str]:
        if not self.backups.is_dir():
            return []
        return sorted(p.name for p in self.backups.iterdir() if p.name != "scan.lock")

    def prompt(self) -> None:
        d = self.doc("prompt.wpd")
        before = d.read_bytes()
        g = self.start(d)
        g.type("EDITONE ")
        g.key("ctrl+shift+F4")
        g.dialog("WordPerfect")
        g.shot("prompt")
        g.key("Escape")
        g.no_dialog()
        assert g.alive() and d.read_bytes() == before, "Escape must cancel"
        g.key("ctrl+shift+F4")
        g.dialog("WordPerfect")
        g.key("Return")
        assert g.exited() == 0
        assert "EDITONE" in self.text(d), "Return must save"
        saved = d.read_bytes()
        g = self.start(d)
        g.type("EDITTWO ")
        g.key("ctrl+shift+F4")
        g.dialog("WordPerfect")
        g.key("alt+n")
        assert g.exited() == 0
        assert d.read_bytes() == saved, "No must not save"

    def full_disk(self) -> str | None:
        if not hasattr(os, "geteuid") or os.geteuid() != 0:
            return "SKIP (needs root for a tmpfs)"
        mnt = self.tmp / "tiny"
        mnt.mkdir()
        res = subprocess.run(["mount", "-t", "tmpfs", "-o", "size=16k", "tmpfs", str(mnt)])
        if res.returncode != 0:
            return "SKIP (cannot mount a tmpfs)"
        try:
            d = mnt / "doc.wpd"
            self.make_doc(d, 4000)
            before = d.read_bytes()
            # No free page, so growing the document past 4096 bytes in place fails halfway.
            (mnt / "filler").write_bytes(b"x" * (16384 - 4096))
            g = self.start(d)
            g.type("word " * 40)
            time.sleep(1.0)
            g.key("ctrl+s")
            g.wait_windows(lambda w: len(w) == 2)
            g.shot("full_disk")
            assert d.read_bytes() == before, "a failed save must not touch the old file"
            assert sorted(p.name for p in mnt.iterdir()) == ["doc.wpd", "filler"]
            self.answer_error(g)
            # Yes at the prompt with a save that fails must keep the document open.
            g.key("ctrl+shift+F4")
            g.dialog("WordPerfect")
            g.key("Return")
            time.sleep(0.8)
            self.answer_error(g)
            assert g.alive(), "a failed save must not close the document"
            assert d.read_bytes() == before
            # With room again the same document saves.
            (mnt / "filler").unlink()
            g.key("ctrl+s")
            time.sleep(0.8)
            g.no_dialog()
            assert "word word" in self.text(d)
            g.key("ctrl+shift+F4")
            assert g.exited() == 0
            return None
        finally:
            for g in self.open:
                g.stop()
            subprocess.run(["umount", str(mnt)], check=False)

    @staticmethod
    def answer_error(g: Gui) -> None:
        w = g.wait_windows(lambda w: len(w) == 2)
        wid = next(x for x in w if x != g.main)
        g.run("windowfocus", "--sync", wid)
        time.sleep(0.2)
        g.key("Return")
        g.no_dialog()

    def legacy(self) -> None:
        d = self.tmp / "old.wp"
        d.write_bytes(WP51)
        g = self.start(d)
        g.type("NEW ")
        g.key("ctrl+s")
        g.dialog("Save Format")
        g.shot("save_format")
        g.key("Escape")
        g.no_dialog()
        assert d.read_bytes() == WP51, "Cancel must leave the WP 5.1 file alone"
        g.key("ctrl+shift+F4")
        g.dialog("WordPerfect")
        g.key("Return")
        g.dialog("Save Format")
        g.key("Escape")
        g.no_dialog()
        assert g.alive(), "a cancelled save must not close the document"
        g.key("ctrl+s")
        g.dialog("Save Format")
        g.key("Return")
        g.no_dialog()
        assert d.read_bytes()[8:12] == bytes([1, 10, 2, 1]), "Return writes WordPerfect 6/7/8"
        g.key("ctrl+s")  # already in WordPerfect format: no more questions
        g.no_dialog()
        g.key("ctrl+shift+F4")
        assert g.exited() == 0

    def recovery(self) -> None:
        prefs = self.tmp / "prefs.ini"
        user_dir = self.tmp / "my backups"
        prefs.write_text(
            "[files]\ntimed_backup_minutes = 1\noriginal_doc_backup = true\n"
            f"backup_dir = {user_dir}\n"
        )
        d = self.doc("crash.wpd")
        original = d.read_bytes()
        crash = self.start("--prefs", prefs, d)
        other = self.start("--prefs", prefs, self.doc("other.wpd"))
        crash.run("windowfocus", "--sync", crash.main)
        crash.type("FIRST ")
        crash.key("ctrl+s")
        assert (self.tmp / "crash.wpdBK!").read_bytes() == original
        saved = d.read_bytes()
        assert saved != original
        crash.type("PRECIOUS ")
        other.type("OTHERDOC ")
        end = time.monotonic() + 75
        while time.monotonic() < end:
            if user_dir.is_dir() and len(list(user_dir.glob("*.wpd"))) == 2:
                break
            time.sleep(1)
        assert len(list(user_dir.glob("*.wpd"))) == 2, "timed backup did not run"
        time.sleep(0.5)
        crash.proc.send_signal(signal.SIGKILL)
        crash.proc.wait()
        assert d.read_bytes() == saved, "the timed backup must not write the user's file"

        # Next start (other instance still running, other preferences): exactly one offer.
        g = self.start(self.doc("third.wpd"))
        g.dialog("Timed Backup")
        g.shot("recover_offer")
        # A start at the same moment must not offer the same document.
        g2 = self.start(self.doc("fourth.wpd"))
        time.sleep(1.0)
        assert g2.windows() == [g2.main]
        g2.run("windowfocus", "--sync", g2.main)
        g2.key("ctrl+shift+F4")
        assert g2.exited() == 0
        g.dialog("Timed Backup")
        g.key("Return")
        g.no_dialog()
        time.sleep(0.5)
        g.shot("recovered")
        assert "crash.wpd (recovered)" in g.name(g.main), g.name(g.main)
        assert d.read_bytes() == saved
        copies = [self.text(p) for p in self.backups.glob("*.wpd")]
        assert any("PRECIOUS" in t for t in copies), copies
        assert len(list(user_dir.glob("*.wpd"))) == 1, "old copy goes once the new one exists"
        # Save asks for a name and proposes the original file.
        g.key("ctrl+s")
        g.dialog("Save As")
        g.shot("recovered_save_as")
        g.key("Escape")
        g.no_dialog()
        g.key("ctrl+shift+F4")
        g.dialog("WordPerfect")
        g.key("alt+n")
        assert g.exited() == 0
        other.run("windowfocus", "--sync", other.main)
        other.key("ctrl+shift+F4")
        other.dialog("WordPerfect")
        other.key("alt+n")
        assert other.exited() == 0
        assert self.recovery_files() == [], self.recovery_files()
        assert list(user_dir.iterdir()) == []
        g = self.start(self.doc("last.wpd"))
        time.sleep(0.5)
        assert g.windows() == [g.main], "nothing to offer after clean exits"
        g.key("ctrl+shift+F4")
        assert g.exited() == 0

    # ---- 5. The file is open in another program, or changed by one; default preferences ----
    def changed(self) -> None:
        ini = self.home / ".wprc" / "wordexact.ini"
        ini.parent.mkdir(exist_ok=True)
        ini.write_text("[files]\noriginal_doc_backup = true\n")
        d = self.doc("shared.wpd")
        original = d.read_bytes()
        a = self.start(d)
        b = self.start(d)
        assert "(Read Only)" in b.name(b.main) and "(Read Only)" not in a.name(a.main)
        a.type("AAAA ")
        a.key("ctrl+s")
        end = time.monotonic() + 5
        while d.read_bytes() == original and time.monotonic() < end:
            time.sleep(0.1)
        assert (self.tmp / "shared.wpdBK!").read_bytes() == original, "preferences not loaded"
        first = d.read_bytes()
        b.type("BBBB ")
        b.key("ctrl+s")
        b.dialog("Save As")
        b.shot("read_only")
        b.key("Escape")
        b.no_dialog()
        assert d.read_bytes() == first, "the read-only window changed the file"
        assert "*" in b.name(b.main), b.name(b.main)
        # A program without the lock: WP 8.1 replaces what it wrote, without a question.
        d.write_bytes(original)
        a.type("CC ")
        a.key("ctrl+s")
        end = time.monotonic() + 5
        while d.read_bytes() == original and time.monotonic() < end:
            time.sleep(0.1)
        assert a.windows() == [a.main], [a.name(w) for w in a.windows()]
        text = self.text(d)
        assert "AAAA" in text and "CC" in text, text
        ini.unlink()


CHECKS = ("prompt", "full_disk", "legacy", "changed", "recovery")


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--binary", type=Path, default=REPO_ROOT / "target/debug/wp-gui")
    ap.add_argument("--cli", type=Path, default=REPO_ROOT / "target/debug/wp-cli")
    ap.add_argument("--display", type=int, default=96)
    ap.add_argument("--shots", type=Path, default=REPO_ROOT / "reference" / "safe_saving")
    ap.add_argument("--only", help="run one check by name")
    ap.add_argument("--list", action="store_true", help="print the names of the checks")
    args = ap.parse_args()
    if args.list:
        print("\n".join(CHECKS))
        return 0
    tmp = Path(tempfile.mkdtemp(prefix="wx_safe_"))
    xvfb = subprocess.Popen(
        ["Xvfb", f":{args.display}", "-screen", "0", "1024x768x24", "-ac", "-noreset"],
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    suite = Suite(args, tmp)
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
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
