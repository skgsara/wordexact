#!/usr/bin/env python3
"""Use wp-gui.exe on a Windows desktop as a person would, and check what it saves.

Starts the program with a document, types into it with real key events (SendInput), uses a few
keys of WP 8.1 (Bold, Center, the Font dialog), saves, closes with Shift+Ctrl+F4 and reads the
file back with wp-cli. Also checks what a program without a console must still do: print --help
into a pipe, and end with an error for a wrong option.

  python scripts/test_windows_gui.py --gui target/debug/wp-gui.exe --cli target/debug/wp-cli.exe

Only Python's standard library is used. Needs a desktop session, as on GitHub's Windows runners;
runs under Wine too.
"""

from __future__ import annotations

import argparse
import ctypes
import json
import os
import subprocess
import sys
import tempfile
import time
from ctypes import wintypes
from pathlib import Path

user32 = ctypes.WinDLL("user32", use_last_error=True)
kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
EnumProc = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
user32.GetForegroundWindow.restype = wintypes.HWND

KEYUP, UNICODE = 2, 4
MOUSE_DOWN, MOUSE_UP = 2, 4
VK = {"shift": 0x10, "ctrl": 0x11, "alt": 0x12, "Return": 0x0D, "Escape": 0x1B, "End": 0x23, "Home": 0x24,
      **{f"F{n}": 0x6F + n for n in range(1, 13)}}


class KeyInput(ctypes.Structure):
    _fields_ = [("vk", wintypes.WORD), ("scan", wintypes.WORD), ("flags", wintypes.DWORD),
                ("time", wintypes.DWORD), ("extra", ctypes.c_size_t)]


class MouseInput(ctypes.Structure):
    _fields_ = [("dx", wintypes.LONG), ("dy", wintypes.LONG), ("data", wintypes.DWORD),
                ("flags", wintypes.DWORD), ("time", wintypes.DWORD), ("extra", ctypes.c_size_t)]


class InputUnion(ctypes.Union):
    _fields_ = [("ki", KeyInput), ("mi", MouseInput)]


class Input(ctypes.Structure):
    _fields_ = [("type", wintypes.DWORD), ("u", InputUnion)]


def send(vk: int, flags: int) -> None:
    extended = 1 if vk in (VK["End"], VK["Home"]) else 0
    item = Input(1, InputUnion(ki=KeyInput(vk, user32.MapVirtualKeyW(vk, 0), flags | extended, 0, 0)))
    if user32.SendInput(1, ctypes.byref(item), ctypes.sizeof(Input)) != 1:
        raise OSError(f"SendInput failed: {ctypes.get_last_error()}")
    time.sleep(0.01)


# Called before each key: brings the window of the program back if another one came in front of it.
before_key = []


def key(combo: str) -> None:
    """Press a key such as "ctrl+s" or "F9"."""
    for check in before_key:
        check()
    codes = [VK[p] if p in VK else ord(p.upper()) for p in combo.split("+")]
    for c in codes:
        send(c, 0)
    for c in reversed(codes):
        send(c, KEYUP)
    time.sleep(0.15)


def type_text(text: str) -> None:
    for ch in text:
        code = user32.VkKeyScanW(ord(ch))
        if code == -1:
            raise ValueError(f"no key for {ch!r}")
        for check in before_key:
            check()
        shift = code >> 8 & 1
        if shift:
            send(VK["shift"], 0)
        send(code & 0xFF, 0)
        send(code & 0xFF, KEYUP)
        if shift:
            send(VK["shift"], KEYUP)
    time.sleep(0.2)


class Gui:
    def __init__(self, exe: Path, *args: str):
        self.proc = subprocess.Popen([str(exe), *args])
        self.main = self.window("wordexact")
        self.front(self.main)
        before_key[:] = [self.keep_front]

    def windows(self) -> dict[int, str]:
        found: dict[int, str] = {}

        @EnumProc
        def each(hwnd, _):
            pid = wintypes.DWORD()
            user32.GetWindowThreadProcessId(wintypes.HWND(hwnd), ctypes.byref(pid))
            if pid.value == self.proc.pid and user32.IsWindowVisible(wintypes.HWND(hwnd)):
                text = ctypes.create_unicode_buffer(256)
                user32.GetWindowTextW(wintypes.HWND(hwnd), text, 256)
                found[hwnd] = text.value
            return True

        user32.EnumWindows(each, 0)
        return found

    def window(self, title: str, timeout: float = 60.0) -> int:
        end = time.monotonic() + timeout
        while time.monotonic() < end:
            for hwnd, text in self.windows().items():
                if title.lower() in text.lower():
                    return hwnd
            if self.proc.poll() is not None:
                raise AssertionError(f"the program ended with {self.proc.returncode}")
            time.sleep(0.1)
        raise AssertionError(f"no window named {title!r} among {list(self.windows().values())}")

    def keep_front(self) -> None:
        """Windows' own pages and its search come to the front by themselves on GitHub's machines and
        would take the keys. A window of the program itself may be there: its dialogs."""
        if user32.GetForegroundWindow() not in self.windows():
            print("another window came to the front:", describe_front())
            self.front(self.active)

    def front(self, hwnd: int) -> None:
        """Bring a window to the front. A press of Alt lets a background process do that; if another
        program holds on to the front, click on the title bar as a person would."""
        self.active = hwnd
        for n in range(30):
            if user32.GetForegroundWindow() == hwnd:
                return
            user32.SetForegroundWindow(wintypes.HWND(hwnd))
            time.sleep(0.2)
            if user32.GetForegroundWindow() == hwnd:
                return
            close_setup_page()
            if n % 2 == 0:
                send(VK["alt"], 0)
                send(VK["alt"], KEYUP)
            else:
                click_title(hwnd)
        raise AssertionError(f"the window does not come to the front; in front is {describe_front()}")


def click_title(hwnd: int) -> None:
    # Above all others first, so that the click reaches it; then an ordinary window again.
    topmost, ordinary, no_move_or_size = -1, -2, 3
    for place in (topmost, ordinary):
        user32.SetWindowPos(wintypes.HWND(hwnd), wintypes.HWND(place), 0, 0, 0, 0, no_move_or_size)
        if place == topmost:
            r = wintypes.RECT()
            user32.GetWindowRect(wintypes.HWND(hwnd), ctypes.byref(r))
            user32.SetCursorPos((r.left + r.right) // 2, r.top + 12)
            for flag in (MOUSE_DOWN, MOUSE_UP):
                item = Input(0, InputUnion(mi=MouseInput(0, 0, 0, flag, 0, 0)))
                user32.SendInput(1, ctypes.byref(item), ctypes.sizeof(Input))
            time.sleep(0.3)


def front_window() -> tuple[int, str, str]:
    """The process, title and class of the window in front."""
    hwnd = user32.GetForegroundWindow()
    text, name, pid = ctypes.create_unicode_buffer(256), ctypes.create_unicode_buffer(256), wintypes.DWORD()
    if hwnd:
        user32.GetWindowTextW(wintypes.HWND(hwnd), text, 256)
        user32.GetClassNameW(wintypes.HWND(hwnd), name, 256)
        user32.GetWindowThreadProcessId(wintypes.HWND(hwnd), ctypes.byref(pid))
    return pid.value, text.value, name.value


def describe_front() -> str:
    pid, text, name = front_window()
    return f"{text!r} of class {name!r}, process {pid}" if pid else "no window"


def close_setup_page() -> None:
    """GitHub's Windows 11 ARM machines show Windows' own page for a Microsoft account over the whole
    screen, and sometimes its search, and they keep the front. End them there; never on a person's computer."""
    pid, text, name = front_window()
    if os.environ.get("GITHUB_ACTIONS") == "true" and text in ("Microsoft account", "Search") and name.startswith("Windows.UI.Core"):
        done = subprocess.run(["taskkill", "/F", "/PID", str(pid)], capture_output=True, text=True)
        print(f"closed Windows' own window {text!r}:", (done.stdout + done.stderr).strip())
        time.sleep(1)


def codes(cli: Path, doc: Path) -> str:
    out = subprocess.run([str(cli), "inspect", "--wpd", str(doc)], capture_output=True, check=True).stdout
    return json.loads(out)["reveal_codes"]


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--gui", type=Path, required=True)
    ap.add_argument("--cli", type=Path, required=True)
    args = ap.parse_args()
    gui_exe, cli = args.gui.resolve(), args.cli.resolve()

    helped = subprocess.run([str(gui_exe), "--help"], capture_output=True, text=True)
    assert helped.returncode == 0 and "--reveal-codes" in helped.stdout, helped
    wrong = subprocess.run([str(gui_exe), "--no-such-option"], capture_output=True, text=True)
    assert wrong.returncode == 2 and "unknown option" in wrong.stderr, wrong
    print("ok: --help and an error message reach a pipe")

    with tempfile.TemporaryDirectory() as tmp:
        doc = Path(tmp) / "smoke test.wpd"
        script = Path(tmp) / "make.jsonl"
        script.write_text("".join(json.dumps(c) + "\n" for c in (
            {"cmd": "insert_text", "text": "First line.\n"}, {"cmd": "save_wpd", "path": str(doc)})))
        subprocess.run([str(cli), "json", "--script", str(script)], check=True, stdout=subprocess.DEVNULL)
        before = doc.read_bytes()

        g = Gui(gui_exe, "--no-reveal-codes", str(doc))
        try:
            key("ctrl+End")
            type_text("Typed on Windows, ")
            key("F6")
            type_text("bold")
            key("F6")
            key("Return")
            key("shift+F7")
            type_text("Centered 100")
            key("F9")
            font = g.window("Font", 15)
            g.front(font)
            key("Escape")
            end = time.monotonic() + 10
            while font in g.windows() and time.monotonic() < end:
                time.sleep(0.1)
            assert font not in g.windows(), "Escape did not close the Font dialog"
            g.front(g.main)
            key("ctrl+s")
            end = time.monotonic() + 15
            while doc.read_bytes() == before and time.monotonic() < end:
                time.sleep(0.1)
            got = codes(cli, doc)
            want = "First line.[HRt]Typed on Windows, [Bold On]bold[Bold Off][HRt][Hd Center on Marg]Centered 100"
            assert want in got, f"{want!r} is not in {got!r}"
            print("ok: typed, formatted and saved; wp-cli reads", repr(want))
            # Another window can have come to the front since; the key would go there.
            g.front(g.main)
            key("ctrl+shift+F4")
            assert g.proc.wait(20) == 0, g.proc.returncode
            print("ok: Shift+Ctrl+F4 ends the program with 0")
        finally:
            if g.proc.poll() is None:
                hung = bool(user32.IsHungAppWindow(wintypes.HWND(g.main)))
                print("windows:", list(g.windows().values()), "in front:", describe_front(), "hung:", hung, file=sys.stderr)
                g.proc.kill()
                g.proc.wait()
    return 0


if __name__ == "__main__":
    sys.exit(main())
