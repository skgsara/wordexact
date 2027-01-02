#!/usr/bin/env python3
"""Phase 14 gate: every command of WP 8.1's menus, opened in live WP and in wordexact.

Both programs get the same document and the same keys, and the command is chosen in the menu with its
underlined letters (WP) or with the arrow keys (wordexact). What is then seen is kept in
`reference/menu_gate/`, which is not in git: `wp/NAME.png` and `ours/NAME.png`, and both beside each other in
`side/NAME.png`. Three kinds of commands are compared:

  dialog  the window that opens: its title, and the names of its controls. WP draws its controls itself, so their
          names were read from the captures by eye and stand in `scripts/menu_gate_controls.txt`. Those of wordexact
          are read from the running program (WORDEXACT_WIDGETS, crates/wp-gui/src/widget_dump.rs).
  act     the codes of the document that is saved afterwards (`alike` of wp_code_probe.py).
  view    what the window shows. The verdict was given by looking at both captures, and stands with its reason
          in `scripts/menu_gate_controls.txt`.

  python3 scripts/gate_phase14_menus.py wp     # once: takes WP's captures (about 15 minutes with --jobs 2)
  python3 scripts/gate_phase14_menus.py        # takes wordexact's, compares, writes docs/re/42-menu-gate.md
  python3 scripts/gate_phase14_menus.py --only 'Format > Line'      # prints only, does not write the table

The exit code is 1 if a command of WP has no counterpart or misses a control that is not written down as left
out on purpose. Needs the setup of reference/NOTES.md, Xvfb, xdotool, ImageMagick and debug builds.
"""

from __future__ import annotations

import argparse
import os
import queue
import re
import shutil
import subprocess
import sys
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import compare_real_files as C  # noqa: E402
import wp_code_probe as P  # noqa: E402

ROOT = C.REPO_ROOT
KEPT = ROOT / "reference" / "menu_gate"
COMMANDS = ROOT / "scripts" / "menu_gate_commands.txt"
CONTROLS = ROOT / "scripts" / "menu_gate_controls.txt"
NOTE = ROOT / "docs" / "re" / "42-menu-gate.md"
GUI, CLI = ROOT / "target/debug/wp-gui", ROOT / "target/debug/wp-cli"

LINES = 'Type ("Aaa bbb.  Ccc ddd? Eee fff! Ggg.") HardReturn () Type ("Second paragraph with words.") HardReturn () Type ("Third line.")'
DOCUMENTS = {
    "text": LINES,
    "tabs": 'Type ("one") Tab () Type ("two") Tab () Type ("three") HardReturn () Type ("four") Tab () Type ("five") Tab () Type ("six")',
    "table": 'Type ("Above") HardReturn () TableCreate (3; 2) Type ("a1") PosCellNext () Type ("b1") PosCellNext () Type ("c1") '
             'PosCellNext () Type ("a2") PosDocBottom () Type ("Below")',
    "parts": LINES + ' PosDocVeryTop () PosLineEnd () FootnoteCreate () Type ("foot") SubstructureExit () EndnoteCreate () Type ("end") '
             'SubstructureExit () PosDocVeryTop () HLineCreate () PosDocVeryTop () BoxCreate (TextBox!) BoxEnd (Save!) PosDocBottom () '
             'CommentCreate () Type ("remark") SubstructureExit ()',
    "hidden": 'Type ("Seen ") HiddenText (On!) Type ("unseen ") HiddenText (Off!) Type ("seen.")',
    "highlight": LINES + ' PosDocVeryTop () SelectMode (On!) PosLineEnd () HighlightToggle ()',
    "master": LINES + ' HardReturn () SubdocInclude ("/work/sub.wpd")',
}


class Command:
    def __init__(self, line: str):
        self.path, letters, self.doc, keys, self.kind = (x.strip() for x in line.split("|"))
        self.letters = letters
        self.keys = keys.split()

    @property
    def name(self) -> str:
        return re.sub(r"[^A-Za-z0-9]+", "_", self.path.replace("¶", "symbols")).strip("_")


def commands(only: str | None) -> list[Command]:
    rows = [Command(x) for x in COMMANDS.read_text().splitlines() if x and not x.startswith("#")]
    return [c for c in rows if not only or re.search(only, c.path)]


class Screen:
    """An X server and what is done on it."""

    def __init__(self, display: int, size: str = "1280x1000x24"):
        x11, s = "/usr/share/fonts/X11", C.SYSROOT
        fp = ",".join([f"{x11}/misc", f"{x11}/75dpi", f"{x11}/100dpi", f"{x11}/Type1",
                       f"{s}/usr/lib/wp8/shlib10/fonts", f"{s}/usr/X11R6/lib/X11/fonts/Type1"])
        self.display = display
        self.env = dict(os.environ, DISPLAY=f":{display}")
        self.proc = subprocess.Popen(["Xvfb", f":{display}", "-screen", "0", size, "-dpi", "100", "-ac", "-fp", fp],
                                     stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        time.sleep(1.2)
        if self.proc.poll() is not None:
            sys.exit(f"Xvfb :{display} did not start; choose another --display")

    def close(self) -> None:
        self.proc.terminate()
        self.proc.wait()

    def xdo(self, *args) -> str:
        return subprocess.run(["xdotool", *map(str, args)], env=self.env, capture_output=True, text=True).stdout

    def click(self, x: int, y: int) -> None:
        self.xdo("mousemove", x, y, "click", 1)

    def press(self, keys: list[str], page: tuple[int, int], pause: float) -> None:
        """Keys by name, and the mouse at places in hundredths of an inch from the corner of the page:
        `@x,y` a click, `@@x,y` two, `@x,y:x,y` a drag. `page` is where that corner is on the screen."""
        for k in keys:
            if k[0] != "@" or len(k) == 1:
                self.xdo("key", k)
                time.sleep(pause)
                continue
            places = [[a + int(b) for a, b in zip(page, at.split(","))] for at in k.strip("@").split(":")]
            self.xdo("mousemove", *places[0])
            time.sleep(0.15)
            if len(places) == 1:
                self.xdo("click", *(["--repeat", 2, "--delay", 60] if k[1] == "@" else []), 1)
            else:
                self.xdo("mousedown", 1)
                for x, y in ((places[0][i] + (places[1][i] - places[0][i]) * n // 4 for i in (0, 1)) for n in range(1, 5)):
                    time.sleep(0.05)
                    self.xdo("mousemove", x, y)
                time.sleep(0.1)
                self.xdo("mouseup", 1)
            time.sleep(0.35)

    def windows(self) -> dict[str, str]:
        """The windows with a title."""
        out = {}
        for w in self.xdo("search", "--onlyvisible", "--maxdepth", 2, "--name", ".").split():
            out[w] = self.xdo("getwindowname", w).strip()
        return out

    def shot(self, dest: Path, window: str | None = None) -> None:
        """A picture of the screen, or of the place of one window on it with what lies above."""
        crop = []
        if window:
            v = dict(x.split("=") for x in self.xdo("getwindowgeometry", "--shell", window).split())
            crop = ["-crop", f"{v['WIDTH']}x{v['HEIGHT']}+{v['X']}+{v['Y']}"]
        subprocess.run(["import", "-window", "root", *crop, "+repage", str(dest)], env=self.env, check=True,
                       stderr=subprocess.DEVNULL)

    def still(self, seconds: float = 6) -> None:
        """Waits until the picture does not change any more (the text cursor may blink)."""
        last, same, end = b"", 0, time.monotonic() + seconds
        while time.monotonic() < end and same < 2:
            now = subprocess.run("import -window root -depth 8 rgb:- | md5sum", shell=True, env=self.env,
                                 capture_output=True).stdout
            same = same + 1 if now == last else 0
            last = now
            time.sleep(0.12)


# ---- WordPerfect -------------------------------------------------------------------------------------

TITLES = {"f": 20, "e": 55, "v": 90, "i": 130, "r": 175, "t": 225, "w": 265, "h": 845}
PROGRAM = {"p": 1035, "e": 1105}


class WordPerfect:
    """One xwp with one document in a directory of its own."""

    def __init__(self, screen: Screen, docs: Path):
        self.s, self.docs = screen, docs
        self.name = f"{os.environ.get('WORDEXACT_CONTAINER', 'wordexact')}_menus_{screen.display}"
        self.dir = Path(tempfile.mkdtemp(prefix="menu_gate_"))
        self.dir.chmod(0o777)
        self.doc: str | None = None

    def stop(self) -> None:
        subprocess.run(["docker", "rm", "-f", self.name], capture_output=True)
        self.doc = None

    def start(self, doc: str) -> None:
        self.stop()
        s = C.SYSROOT.resolve()
        cmd = ["docker", "run", "-d", "--name", self.name, "--security-opt", "seccomp=unconfined", "-w", "/work",
               "--tmpfs", "/work:rw,mode=1777", "--tmpfs", "/home/wp:rw,mode=1777", "-v", "/tmp/.X11-unix:/tmp/.X11-unix",
               "-v", f"{self.docs}:/docs:ro", "-v", f"{self.dir}:/batch",
               "-v", f"{s}/lib/ld-linux.so.1.9.11:/lib/ld-linux.so.1:ro", "-v", f"{s}/usr/lib/wp8:/usr/lib/wp8:ro",
               "-v", f"{s}/usr/lib/libc5-compat:/usr/lib/libc5-compat:ro", "-v", f"{s}/usr/X11R6:/usr/X11R6:ro",
               # On current kernels WP Draw stops at once; a copy changed for the lab is used if there is one (note 38).
               *(["-v", f"{KEPT}/xwpdraw:/usr/lib/wp8/wpbin/xwpdraw:ro"] if (KEPT / "xwpdraw").is_file() else []),
               "-e", f"DISPLAY=:{self.s.display}", "-e", "HOME=/home/wp", "-e", "USER=root", "-e", "LANG=C",
               "-e", "PATH=/usr/lib/wp8/wpbin:/usr/lib/wp8/shbin10:/usr/bin:/bin",
               "-e", "LD_LIBRARY_PATH=/usr/lib/wp8/wpbin:/usr/lib/wp8/shlib10:/usr/lib/libc5-compat:/lib:/usr/lib",
               C.DOCKER_IMAGE, "sh", "-c",
               f"cp /docs/{doc}.wpd doc.wpd; cp /docs/text.wpd sub.wpd; exec setarch x86_64 -R /usr/lib/wp8/wpbin/xwp "
               f"-display :{self.s.display} /work/doc.wpd"]
        subprocess.run(cmd, check=True, capture_output=True)
        end = time.monotonic() + 40
        while not any("doc.wpd" in n for n in self.s.windows().values()):
            if time.monotonic() > end:
                self.s.shot(KEPT / "wp_stall.png")
                raise RuntimeError("WP did not open the document")
            time.sleep(0.3)
        self.s.still()
        self.doc = doc
        self.at_rest = self.s.windows()

    def choose(self, c: Command) -> None:
        letters = c.letters
        if c.path.startswith("Program"):
            self.s.click(PROGRAM[letters[0]], 15)
        else:
            self.s.click(TITLES[letters[0]], 15)
        time.sleep(0.35)
        for k in re.findall(r"@\d+|.", letters[1:]):
            if k[0] == "@":  # a click at this height: Thesaurus and Highlight have the same letter
                self.s.click(TITLES[letters[0]] + 10, int(k[1:]))
            else:
                self.s.xdo("key", k)
            time.sleep(0.25)

    def press(self, keys: list[str]) -> None:
        self.s.press(keys, (6, 99), 0.08)

    def run(self, c: Command, out: Path) -> str:
        """Returns what was seen: the title of the new window, or nothing."""
        if self.doc != c.doc:
            self.start(c.doc)
        self.s.xdo("mousemove", 870, 500)
        main = next(w for w, n in self.at_rest.items() if "doc.wpd" in n)
        self.s.xdo("windowfocus", main)
        before, after = (c.keys[:c.keys.index("~")], c.keys[c.keys.index("~") + 1:]) if "~" in c.keys else (c.keys, [])
        self.press(before)
        self.choose(c)
        title = ""
        if c.kind == "dialog":
            end = time.monotonic() + 8
            new: dict = {}
            while not new and time.monotonic() < end:
                time.sleep(0.25)
                new = {w: n for w, n in self.s.windows().items() if w not in self.at_rest}
            self.s.still()
            new = {w: n for w, n in self.s.windows().items() if w not in self.at_rest}
            if new:
                wid = list(new)[-1]
                title = new[wid]
                self.s.shot(out / f"{c.name}.png", wid)
                (out / f"{c.name}.txt").write_text("\n".join(new.values()) + "\n")
                for _ in range(2):
                    self.s.xdo("windowfocus", wid, "key", "Escape")
                    time.sleep(0.4)
                    if self.s.windows().keys() == self.at_rest.keys():
                        break
                else:
                    self.stop()
            else:
                self.s.shot(out / f"{c.name}.png")
                self.stop()
            if c.keys:
                self.stop()
            return title
        self.s.still()
        self.press(after)
        self.s.still()
        new = {w: n for w, n in self.s.windows().items() if w not in self.at_rest}
        title = "; ".join(new.values())
        self.s.shot(out / f"{c.name}.png")
        (out / f"{c.name}.txt").write_text("\n".join(new.values()) + "\n")
        if c.kind == "act":
            self.s.xdo("key", "Right")  # with a selection WP asks whether to save only that
            self.s.xdo("key", "ctrl+s")
            self.s.still()
            time.sleep(0.5)
            subprocess.run(["docker", "exec", self.name, "cp", "/work/doc.wpd", "/batch/saved.wpd"], capture_output=True)
            if (self.dir / "saved.wpd").exists():
                shutil.move(self.dir / "saved.wpd", out / f"{c.name}.wpd")
        self.stop()
        return title


def make_documents() -> Path:
    docs = KEPT / "docs"
    if all((docs / f"{n}.wpd").is_file() for n in DOCUMENTS):
        return docs
    docs.mkdir(parents=True, exist_ok=True)
    return docs


def document_cases() -> str:
    return "\n".join(f"== {n}\n" + re.sub(r"\) (?=[A-Z])", ")\n", body) for n, body in DOCUMENTS.items())


def take_wp(rows: list[Command], displays: list[int]) -> None:
    docs = make_documents()
    missing = [n for n in DOCUMENTS if not (docs / f"{n}.wpd").is_file()]
    if missing:
        got = P.run([c for c in P.read_cases(document_cases()) if c[0] in missing], displays[0],
                    f"{os.environ.get('WORDEXACT_CONTAINER', 'wordexact')}_docs", KEPT / "make", CLI, 30.0)
        for n, data in got.items():
            if not data:
                sys.exit(f"WP did not make the document {n}")
            (docs / f"{n}.wpd").write_bytes(data)
    out = KEPT / "wp"
    out.mkdir(parents=True, exist_ok=True)
    todo: queue.Queue = queue.Queue()
    for c in sorted(rows, key=lambda c: (c.doc, bool(c.keys), c.kind)):
        todo.put(c)

    def worker(display: int) -> None:
        screen = Screen(display)
        wp = WordPerfect(screen, docs)
        try:
            while True:
                try:
                    c = todo.get_nowait()
                except queue.Empty:
                    return
                t = time.monotonic()
                try:
                    title = wp.run(c, out)
                except (RuntimeError, subprocess.CalledProcessError, StopIteration) as e:
                    title = f"FAILED {e!r}"
                    wp.stop()
                print(f"{c.path}: {title!r} ({time.monotonic() - t:.0f} s)", flush=True)
        finally:
            wp.stop()
            screen.close()

    with ThreadPoolExecutor(len(displays)) as pool:
        list(pool.map(worker, displays))


# ---- wordexact ----------------------------------------------------------------------------------------

# Where a command of WP has another place or name here.
RENAMED = {
    "View > Show ¶": "View/Show \u00b6",
    "Help > Online Help": "Help/Online Help...",
    "Help > About Corel WordPerfect...": "Help/About wordexact...",
    "Program > New Window": "Window/New Window",
    "Program > Open Window...": "Window/Open Window...",
    "Program > Remote Window...": "File/Remote Window...",
    "Program > Save All": "File/Save All",
    "Program > File Manager...": "File/File Manager...",
    "Program > Printer Control...": "File/Printer Control...",
    "Program > Exit": "File/Exit",
    "Program > Preferences": "File/Preferences...",
}
ALT = {"File": "f", "Edit": "e", "View": "v", "Insert": "i", "Format": "r", "Tools": "t", "Window": "w", "Help": "h"}


class Row:
    """A line of the list of controls wordexact writes."""

    def __init__(self, line: str):
        f = line.rstrip("\n").split("\t")
        self.depth, self.kind = int(f[0]), f[1]
        self.x, self.y, self.w, self.h, active, self.focus, self.label_w, self.label_h = map(int, f[2:10])
        self.active = bool(active)
        self.label, self.value = f[10], f[11]
        self.entries = f[12].split("|") if f[12] else []


def read_rows(path: Path) -> list[list[Row]]:
    """The windows, the newest first, each a list of rows with the window itself in front."""
    out: list[list[Row]] = []
    for line in path.read_text().splitlines():
        row = Row(line)
        if row.depth == 0:
            out.append([])
        out[-1].append(row)
    return out


def plain(label: str) -> str:
    return label.replace("&&", "\0").replace("&", "").replace("\0", "&").replace("\\/", "/").strip()


def menu_steps(rows: list[list[Row]], wanted: str) -> list[int] | None:
    """How many entries lie above the command in each menu on the way to it."""
    parts = [x for x in re.split(r"(?<!\\)/", wanted)]
    for bar in (r for w in rows for r in w if r.kind == "MenuBar"):
        entries, at, steps = bar.entries, 0, []
        for level, part in enumerate(parts):
            part, above, found = part.replace("\\/", "/").strip(), 0, False
            while at < len(entries) and entries[at] != "":
                e = entries[at]
                name = plain(e.lstrip(">-") if e[0] in ">-" else e)
                if name == part:
                    if e[0] == "-":
                        return None
                    found, at = True, at + 1
                    break
                above += e[0] != "-"
                at += 1
                if e[0] == ">":  # over the entries of a submenu
                    depth = 1
                    while depth:
                        depth += 1 if entries[at][:1] == ">" else -1 if entries[at] == "" else 0
                        at += 1
            if not found:
                break
            if level:
                steps.append(above)
        else:
            return steps
    return None


class Ours:
    """One wp-gui with a document and a home directory of its own."""

    def __init__(self, screen: Screen, docs: Path):
        self.s, self.docs = screen, docs

    def run(self, c: Command, out: Path) -> str:
        home = Path(tempfile.mkdtemp(prefix="menu_gate_"))
        for f in ("doc", "sub"):
            shutil.copyfile(self.docs / f"{c.doc if f == 'doc' else 'text'}.wpd", home / f"{f}.wpd")
        names = home / "widgets"
        env = dict(self.s.env, HOME=str(home), XDG_RUNTIME_DIR=str(home), WORDEXACT_WIDGETS=str(names), USER="root")
        env.pop("XDG_CONFIG_HOME", None)
        log = open(home / "log", "w")
        p = subprocess.Popen([str(GUI), "--no-reveal-codes", str(home / "doc.wpd")], env=env, stderr=log, cwd=home,
                             stdout=subprocess.DEVNULL)
        try:
            return self.drive(c, out, home, names, p)
        finally:
            for w in self.s.windows():  # windows of a second process, too
                pid = self.s.xdo("getwindowpid", w).strip()
                if pid and int(pid) != p.pid:
                    subprocess.run(["kill", pid], capture_output=True)
            p.kill()
            p.wait()
            log.close()
            if "panicked" in (home / "log").read_text(errors="replace"):
                print(f"PANIC {c.path}: {(home / 'log').read_text()[:800]}", flush=True)
            shutil.rmtree(home, ignore_errors=True)

    def drive(self, c: Command, out: Path, home: Path, names: Path, p: subprocess.Popen) -> str:
        end = time.monotonic() + 15
        while not (names.exists() and any("doc.wpd" in w[0].label for w in read_rows(names))):
            if time.monotonic() > end or p.poll() is not None:
                raise RuntimeError("wp-gui did not open the document")
            time.sleep(0.1)
        main = next(w for w, n in self.s.windows().items() if "doc.wpd" in n)
        self.s.xdo("mousemove", 850, 600, "windowfocus", "--sync", main)
        before, after = (c.keys[:c.keys.index("~")], c.keys[c.keys.index("~") + 1:]) if "~" in c.keys else (c.keys, [])
        self.s.press(before, (3, 106), 0.03)
        time.sleep(0.4)
        rows = read_rows(names)
        steps = menu_steps(rows, RENAMED.get(c.path, c.path.replace("/", "\\/").replace(" > ", "/")))
        for ext in ("png", "tsv", "wpd"):
            (out / f"{c.name}.{ext}").unlink(missing_ok=True)
        if steps is None:
            return "NOT THERE"
        top = RENAMED.get(c.path, c.path).split(" > ")[0].split("/")[0]
        self.s.xdo("key", f"alt+{ALT[top]}")
        time.sleep(0.25)
        for level, n in enumerate(steps):
            if level:
                self.s.xdo("key", "Right")
                time.sleep(0.15)
            else:
                n += 1  # no entry is chosen at first
            if n:
                self.s.xdo("key", *["Down"] * n)
            time.sleep(0.1)
        at_rest = self.s.windows().keys()
        self.s.xdo("key", "Return")
        time.sleep(0.4)
        self.s.still(4)
        self.s.press(after, (3, 106), 0.03)
        if after:
            self.s.still(4)
        time.sleep(0.2)
        new = {w: n for w, n in self.s.windows().items() if w not in at_rest}
        shutil.copyfile(names, out / f"{c.name}.tsv") if names.exists() else None
        if c.kind == "dialog" and new:
            self.s.shot(out / f"{c.name}.png", list(new)[-1])
            return list(new.values())[-1]
        self.s.shot(out / f"{c.name}.png")
        if c.kind == "act":
            self.s.xdo("key", "ctrl+s")
            time.sleep(0.3)
            self.s.still(3)
            shutil.copyfile(home / "doc.wpd", out / f"{c.name}.wpd")
        return "; ".join(new.values())


def take_ours(rows: list[Command], displays: list[int]) -> dict[str, str]:
    docs, out = make_documents(), KEPT / "ours"
    out.mkdir(parents=True, exist_ok=True)
    todo: queue.Queue = queue.Queue()
    for c in rows:
        todo.put(c)
    seen = {}

    def worker(display: int) -> None:
        screen = Screen(display)
        ours = Ours(screen, docs)
        try:
            while True:
                try:
                    c = todo.get_nowait()
                except queue.Empty:
                    return
                try:
                    seen[c.path] = ours.run(c, out)
                except (RuntimeError, subprocess.CalledProcessError, StopIteration) as e:
                    seen[c.path] = f"FAILED {e!r}"
                print(f"{c.path}: {seen[c.path]!r}", flush=True)
        finally:
            screen.close()

    with ThreadPoolExecutor(len(displays)) as pool:
        list(pool.map(worker, displays))
    return seen


# ---- the comparison ------------------------------------------------------------------------------------

def norm(name: str) -> str:
    name = plain(name).replace("\\n", " ").replace("<br>", " ").lower()
    return re.sub(r"[\s:]+", " ", name.replace("...", " ")).strip()


def read_controls() -> dict[str, list[str]]:
    out = {}
    for line in CONTROLS.read_text().splitlines():
        if line and not line.startswith("#"):
            path, *rest = line.split(" | ")
            out[path] = rest
    return out


def compare_dialog(c: Command, seen: list[str]) -> tuple[bool, str, str, str]:
    """(passed, title in WP, controls, verdict)"""
    if len(seen) < 2:
        return False, seen[0] if seen else "?", "", "controls not read"
    title, wanted = seen[0], [x.strip() for x in seen[1].split(";")]
    shown = "; ".join(x.split(" ! ")[0].split(" = ")[0] for x in wanted)
    file = KEPT / "ours" / f"{c.name}.tsv"
    if not file.exists():
        return False, title, shown, "**no window opens here**"
    windows = read_rows(file)
    main = [w for w in windows if any(r.kind == "MenuBar" and len(r.entries) > 150 for r in w)]
    rest = [w for w in windows if w not in main]
    rows = [r for w in (rest or main) for r in w]
    names = [norm(r.label) for r in rows] + [norm(e.lstrip(">-")) for r in rows for e in r.entries] + [norm(r.value) for r in rows]
    names = [n for n in names if n]
    missing, left_out = [], []
    for x in wanted:
        name, _, reason = x.partition(" ! ")
        theirs, _, mine = name.partition(" = ")
        if reason:
            left_out.append(f"{theirs} ({reason})")
            continue
        want = norm((mine or theirs).replace("& ", "&& "))
        if not any(n == want or n.startswith(want + " ") or (mine and want in n) for n in names):
            missing.append(theirs)
    ours = rest[0][0].label if rest else "in the document window"
    notes = [f"titled {ours}"] if norm(ours) != norm(title) else []
    if missing:
        notes.insert(0, "**missing: " + "; ".join(missing) + "**")
    if left_out:
        notes.append("left out: " + "; ".join(left_out))
    return not missing, title, shown, "; ".join(notes) or "same"


def compare_act(c: Command) -> tuple[bool, str, str, str]:
    theirs, ours = (KEPT / d / f"{c.name}.wpd" for d in ("wp", "ours"))
    if not (theirs.exists() and ours.exists()):
        return False, "", "", "**no document saved**"
    a, b = (P.show(P.area(f.read_bytes()), full=False) for f in (theirs, ours))
    b = re.sub(r"/tmp/menu_gate_\w+/", "/work/", b)  # where the documents lay
    a_full, b_full = (P.show(P.area(f.read_bytes()), full=True) for f in (theirs, ours))
    if not P.alike(a, b):
        print(f"{c.path}\n  WP   {a}\n  ours {b}")
        return False, "", "", "**other codes**"
    return True, "", "", "same codes" + ("" if P.alike(a_full, b_full) else ", other bytes in them")


def compare(rows: list[Command], write: bool) -> bool:
    seen, table, good = read_controls(), [], 0
    for c in rows:
        if c.kind == "dialog":
            ok, title, controls, verdict = compare_dialog(c, seen.get(c.path, []))
        elif c.kind == "act" and c.path not in seen:
            ok, title, controls, verdict = compare_act(c)
        else:
            mark, *why = seen.get(c.path, ["?"])
            ok, title, controls = mark == "ok", "", ""
            verdict = ("" if ok else "**" if mark == "no" else "not judged") + (why[0] if why else "") + ("**" if mark == "no" else "")
        good += ok
        table.append((c.path, title, controls, ok, verdict))
        side = KEPT / "side"
        side.mkdir(exist_ok=True)
        pair = [str(KEPT / d / f"{c.name}.png") for d in ("wp", "ours") if (KEPT / d / f"{c.name}.png").exists()]
        subprocess.run(["convert", *pair, "-gravity", "North", "+append", str(side / f"{c.name}.png")], check=False)
        if not ok:
            print(f"FAIL {c.path}: {verdict.strip('*')}")
    print(f"{good} of {len(rows)} commands pass")
    if write:
        text = NOTE.read_text() if NOTE.exists() else "# The menu gate\n"
        lines = ["<!-- generated by scripts/gate_phase14_menus.py: do not edit below -->", "",
                 f"{good} of {len(rows)} commands pass.", "",
                 "| Command | Window in WP | Its controls | Passes | In wordexact |", "|---|---|---|---|---|"]
        cell = lambda s: s.replace("|", "\\|").replace("<", "&lt;")  # noqa: E731
        lines += [f"| {cell(p)} | {cell(t)} | {cell(k)} | {'yes' if ok else 'no'} | {cell(v)} |" for p, t, k, ok, v in table]
        NOTE.write_text(text.split("<!-- generated")[0] + "\n".join(lines) + "\n")
    return good == len(rows)


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("step", nargs="?", default="compare", choices=["compare", "wp"])
    ap.add_argument("--only", help="a regular expression for the path of the command")
    ap.add_argument("--kind", choices=["dialog", "act", "view"])
    ap.add_argument("--again", action="store_true", help="compare the captures that are there")
    ap.add_argument("--jobs", type=int, default=2)
    ap.add_argument("--display", type=int, default=130, help="the first of --jobs X display numbers")
    a = ap.parse_args()
    rows = [c for c in commands(a.only) if not a.kind or c.kind == a.kind]
    displays = list(range(a.display, a.display + a.jobs))
    if a.step == "wp":
        take_wp(rows, displays)
        return 0
    if not a.again:
        take_ours(rows, displays)
    return 0 if compare(rows, write=not a.only and not a.kind) else 1


if __name__ == "__main__":
    sys.exit(main())
