"""The controls of a running wp-gui by their names, for the scripts that use its windows.

wp-gui writes them to the file named in WORDEXACT_WIDGETS (crates/wp-gui/src/widget_dump.rs). Everything is still
done with the mouse and the keyboard; the list only says where a control is, whatever fonts the machine has.
"""

from __future__ import annotations

import re
import time
from pathlib import Path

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


def norm(name: str) -> str:
    name = plain(name).replace("\\n", " ").replace("<br>", " ").lower()
    return re.sub(r"[\s:]+", " ", name.replace("...", " ")).strip()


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


class Controls:
    """Mixed into the class that drives a wp-gui: it has `run` (xdotool), `key`, `main` and `windows`, and its
    program writes the list to `self.names`."""

    names: Path

    def rows(self) -> list[list[Row]]:
        # A list that was written before the last click says nothing about it.
        time.sleep(0.25)
        return read_rows(self.names)

    def choose(self, path: str) -> None:
        """Choose a command of the menus: `Format/Line/Height...`; a slash in a name is written `\\/`."""
        steps = menu_steps(self.rows(), path)
        assert steps is not None, f"{path} is not in the menus, or grey"
        # A menu that opens under the mouse chooses what is there.
        self.run("windowfocus", "--sync", self.main)
        self.run("mousemove", 1000, 740)
        self.key(f"alt+{ALT[path.split('/')[0]]}")
        for level, n in enumerate(steps):
            if level:
                self.key("Right")
                time.sleep(0.15)
            if n + (level == 0):
                self.run("key", *["Down"] * (n + (level == 0)))
                time.sleep(0.1)
        self.key("Return")
        time.sleep(0.3)

    def find(self, name: str, kinds: str = "", nth: int = 0) -> tuple[str, Row]:
        """The window on top with a control of this name, and the control."""
        end = time.monotonic() + 4
        while True:
            lists = self.rows()
            for w in reversed(self.windows()):
                title = self.name(w)
                own = [x for x in lists if x[0].label == title]
                rows = [r for x in own for r in x[1:] if norm(r.label) == norm(name) and (not kinds or r.kind in kinds.split())]
                if len(rows) > nth:
                    return w, rows[nth]
            if time.monotonic() > end:
                seen = [r.label for x in lists if x[0].label != self.name(self.main) for r in x if r.label]
                raise AssertionError(f"no control {name!r} {kinds}; there are {seen}")

    def _click(self, wid: str, x: int, y: int) -> None:
        v = dict(line.split("=") for line in self.run("getwindowgeometry", "--shell", wid).split())
        self.run("mousemove", int(v["X"]) + x, int(v["Y"]) + y)
        self.run("click", 1)
        time.sleep(0.25)

    def press(self, name: str, kinds: str = "", nth: int = 0) -> None:
        """Click a button, a check mark or a radio button."""
        wid, r = self.find(name, kinds, nth)
        assert r.active, f"{name!r} is grey"
        self._click(wid, r.x + min(r.w // 2, 10 if r.kind in ("Check", "Radio") else r.w), r.y + r.h // 2)
        if wid == self.main:
            self.run("mousemove", 400, 450)  # a QuickTip would count as a window; the keys go to the page
            time.sleep(0.2)

    def field(self, name: str, nth: int = 0) -> tuple[str, Row]:
        """The field with this label, or the one in the row behind a button with it."""
        try:
            return self.find(name, "Input", nth)
        except AssertionError:
            wid, r = self.find(name, "", nth)
            title = self.name(wid)
            fields = [f for x in self.rows() if x[0].label == title for f in x if f.kind == "Input"
                      and f.x >= r.x and f.y < r.y + r.h and r.y < f.y + f.h]
            if fields:
                return wid, min(fields, key=lambda f: f.x)
            fields = [f for x in self.rows() if x[0].label == title for f in x if f.kind == "Input" and f.y > r.y]
            assert fields, f"no field beside or under {name!r}"
            return wid, min(fields, key=lambda f: f.y)

    def put(self, name: str, text: str, nth: int = 0) -> None:
        """Type into the field with this label."""
        wid, r = self.field(name, nth)
        self._click(wid, r.x + r.w // 2, r.y + r.h // 2)
        self.run("key", "ctrl+a")
        self.run("type", "--", text)
        time.sleep(0.2)

    def pick(self, name: str, line: str, nth: int = 0) -> None:
        """Choose a line of a list that opens."""
        wid, r = self.find(name, "Choice MenuButton InputChoice", nth)
        at = [norm(e) for e in r.entries].index(norm(line))
        now = [norm(e) for e in r.entries].index(norm(r.value)) if r.kind == "Choice" and norm(r.value) in [norm(e) for e in r.entries] else -1
        self._click(wid, r.x + r.w // 2, r.y + r.h // 2)
        # The list opens at its present line, or with none chosen.
        move = at - now if now >= 0 else at + 1
        self.run("key", *(["Down"] * move if move > 0 else ["Up"] * -move))
        time.sleep(0.1)
        self.key("Return")
