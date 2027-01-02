#!/usr/bin/env python3
"""Compare wordexact with live WordPerfect 8.1 over three sets of real files.

Sets (see ROADMAP.md, Phase 11):
  legacy    corpus-v1 wp42_and_mac, wp50, wp51 (286 files; import)
  native    corpus-v1 wp60, wp61_81_bare       (49 files; WP 6-8)
  shipped   Corel's US templates and samples   (99 files; gitignored)

Step 1, `oracle`: get WP's own view of every file once and cache it under the
gitignored `reference/real_files/`. A PerfectScript macro makes one xwp session
open, page through, count and re-save a whole batch, so no dialog has to be
driven. If xwp stops making progress (a dialog, a hang), the file it stopped on
is recorded with a screenshot, xwp is restarted, and the batch goes on. WP's
`cvt` program supplies its plain-text view. Interrupted runs resume.
WP keeps the line and page ends stored in a WP 6-8 file wherever it has no reason
to lay the text out again, so these files go through WP a second time without them.

Step 2, `compare`: run wp-cli on the original files and report, per file:
text equal, page count equal, soft line ends equal (same text around them), raw
(undecoded) codes, graphics boxes and lines that are not laid out or imported, import errors and, for legacy files, how the formatting codes
differ from those in WP's converted file. JSON plus a short table.

`oracle` ends with the step `printed`, which can also be run alone: WP prints every
file whose `meta.json` has no `printed_pages` yet (scripts/wp_print_reference.py,
headless) and the `%%Pages` count of its PostScript is stored there; 0 means WP
printed nothing. Only that one field is added to an existing `meta.json`.

  python3 scripts/compare_real_files.py oracle  [--sets legacy native shipped]
  python3 scripts/compare_real_files.py printed [--sets native shipped]
  python3 scripts/compare_real_files.py compare [--out report.json]
"""

from __future__ import annotations

import argparse
import collections
import datetime
import difflib
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
REF = REPO_ROOT / "reference"
SYSROOT = REF / "sysroot"
CORPUS = REF / "corpus" / "filtered"
CACHE = REF / "real_files"
DOCKER_IMAGE = "debian:bookworm-slim"
SETS = ("legacy", "native", "shipped")
# WP's layout of a WP 6-8 file without its stored line ends. `reflow.wpd` of earlier versions lost a space
# wherever a line had ended behind two of them.
REFLOW = "reflow2.wpd"

# WP counts from the top of the document: PosPageNext either reaches a new page
# or, on the last one, runs to the end of the document and then stays there.
MACRO = """Application (A1; "WordPerfect"; Default; "US")
For (i; %d; i <= %d; i + 1)
FileOpen ("/batch/in/" + NumStr(i; 0) + ".wp")
PosDocVeryTop ()
n := 1
s := 0
Repeat
p := ?Page
l := ?Line
PosPageNext ()
If ((?Page <> p) Or (?Line < l))
n := n + 1
s := 0
Else
s := s + 1
EndIf
Until (s >= 2)
q := ?Page
FileSave ("/batch/out/" + NumStr(i; 0) + "_" + NumStr(n; 0) + "_" + NumStr(q; 0) + ".wpd"; WordPerfect_60!; Yes!)
Close (No!)
EndFor
"""


def collect(sets: list[str]) -> list[dict]:
    found: list[tuple[str, str, Path]] = []
    if "legacy" in sets:
        for d in ("wp42_and_mac", "wp50", "wp51"):
            found += [("legacy", d, p) for p in sorted((CORPUS / d).glob("*"))]
    if "native" in sets:
        for d in ("wp60", "wp61_81_bare"):
            found += [("native", d, p) for p in sorted((CORPUS / d).glob("*"))]
    if "shipped" in sets:
        wp8 = SYSROOT / "usr/lib/wp8"
        found += [("shipped", "template", p) for p in sorted((wp8 / "wpexpdocs/us").glob("*.wpt"))]
        found += [
            ("shipped", "sample", p)
            for p in sorted((wp8 / "samples").glob("*"))
            if p.is_file() and p.read_bytes()[:4] == b"\xffWPC" and p.suffix != ".wpg"
        ]
    out = []
    for st, kind, p in found:
        if p.is_file():
            sha = hashlib.sha256(p.read_bytes()).hexdigest()
            out.append({"set": st, "kind": kind, "name": p.name, "path": p, "sha": sha,
                        "cache": CACHE / st / sha[:16]})
    return out


# --------------------------------------------------------------------- oracle


class Xwp:
    """Xvfb plus Docker containers that see the sysroot read-only."""

    def __init__(self, display: int, batch: Path):
        self.display, self.batch = display, batch
        self.name = f"{os.environ.get('WORDEXACT_CONTAINER', 'wordexact_real')}_{os.getpid()}"
        self.mounts: list[str] = []  # further arguments for `docker run`
        self.xvfb: subprocess.Popen | None = None

    def __enter__(self) -> "Xwp":
        x11 = "/usr/share/fonts/X11"
        fp = ",".join([f"{x11}/misc", f"{x11}/75dpi", f"{x11}/100dpi", f"{x11}/Type1",
                       f"{SYSROOT}/usr/lib/wp8/shlib10/fonts", f"{SYSROOT}/usr/X11R6/lib/X11/fonts/Type1"])
        self.xvfb = subprocess.Popen(
            ["Xvfb", f":{self.display}", "-screen", "0", "1280x960x24", "-dpi", "100", "-ac", "-fp", fp],
            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        time.sleep(1.5)
        if self.xvfb.poll() is not None:
            sys.exit(f"Xvfb :{self.display} did not start; choose another --display")
        return self

    def __exit__(self, *_exc) -> None:
        self.stop()
        if self.xvfb:
            self.xvfb.terminate()
            self.xvfb.wait()

    def docker(self, shell: str, detach: bool) -> subprocess.CompletedProcess:
        self.stop()
        s = SYSROOT.resolve()
        cmd = ["docker", "run", *(["-d"] if detach else ["--rm"]), "--name", self.name,
               "--security-opt", "seccomp=unconfined",  # setarch -R: libc5 needs no ASLR
               "--user", f"{os.getuid()}:{os.getgid()}", "-w", "/work",
               "--tmpfs", "/work:rw,mode=1777", "--tmpfs", "/home/wp:rw,mode=1777",
               *self.mounts, "-v", "/tmp/.X11-unix:/tmp/.X11-unix", "-v", f"{self.batch}:/batch",
               "-v", f"{s}/lib/ld-linux.so.1.9.11:/lib/ld-linux.so.1:ro",
               "-v", f"{s}/usr/lib/wp8:/usr/lib/wp8:ro",
               "-v", f"{s}/usr/lib/libc5-compat:/usr/lib/libc5-compat:ro",
               "-v", f"{s}/usr/X11R6:/usr/X11R6:ro",
               "-e", f"DISPLAY=:{self.display}", "-e", "HOME=/home/wp", "-e", "USER=root", "-e", "LANG=C",
               "-e", "PATH=/usr/lib/wp8/wpbin:/usr/lib/wp8/shbin10:/usr/bin:/bin",
               "-e", "LD_LIBRARY_PATH=/usr/lib/wp8/wpbin:/usr/lib/wp8/shlib10:/usr/lib/libc5-compat:/lib:/usr/lib",
               DOCKER_IMAGE, "sh", "-c", shell]
        return subprocess.run(cmd, check=detach, capture_output=True, text=True)

    def stop(self) -> None:
        subprocess.run(["docker", "rm", "-f", self.name], capture_output=True)

    def alive(self) -> bool:
        out = subprocess.run(["docker", "inspect", "-f", "{{.State.Running}}", self.name],
                             capture_output=True, text=True).stdout
        return out.strip() == "true"

    def dismiss_format_dialog(self) -> bool:
        """WP asks for the format of files without a WPC header; accept its guess."""
        env = dict(os.environ, DISPLAY=f":{self.display}")
        win = subprocess.run(["xdotool", "search", "--onlyvisible", "--name", "^Convert File$"],
                             env=env, capture_output=True, text=True).stdout.split()
        if win:  # no window manager: keys go to the window under the pointer
            subprocess.run(["xdotool", "mousemove", "--window", win[0], "60", "50", "key", "Return"],
                           env=env, capture_output=True)
        return bool(win)

    def shot(self, dest: Path) -> None:
        subprocess.run(["import", "-window", "root", str(dest)],
                       env=dict(os.environ, DISPLAY=f":{self.display}"), capture_output=True)


CVT = r"""for f in /batch/in/*.wp; do b=$(basename $f .wp); cp $f a.wp; rm -f o t
timeout 30 setarch x86_64 -R /usr/lib/wp8/shbin10/cvt -o a.wp o wp60 >/dev/null 2>&1; [ -s o ] && cp o /batch/cvt/$b.wpd
timeout 30 setarch x86_64 -R /usr/lib/wp8/shbin10/cvt -ol a.wp t asci >/dev/null 2>&1; [ -s t ] && cp t /batch/cvt/$b.txt
done"""


def run_oracle(files: list[dict], wp_cli: Path, display: int, batch_size: int, stall: int, retry: bool) -> None:
    def pending(f: dict) -> bool:
        m = f["cache"] / "meta.json"
        return not m.is_file() or (retry and json.loads(m.read_text())["status"] != "ok")

    todo = list({f["sha"]: f for f in files if pending(f)}.values())
    print(f"oracle: {len(files) - len(todo)} cached, {len(todo)} to do", flush=True)
    if not todo:
        return
    batch = (CACHE / f"_batch_{os.getpid()}").resolve()
    with Xwp(display, batch) as wp:
        for start in range(0, len(todo), batch_size):
            group = todo[start:start + batch_size]
            shutil.rmtree(batch, ignore_errors=True)
            for d in ("in", "out", "cvt"):
                (batch / d).mkdir(parents=True)
            for i, f in enumerate(group, 1):
                shutil.copyfile(f["path"], batch / "in" / f"{i}.wp")
            wp.docker(CVT, detach=False)
            first = 1
            while first <= len(group):
                first = run_batch(wp, wp_cli, batch, group, first, stall)
            print(f"oracle: {min(start + batch_size, len(todo))}/{len(todo)}", flush=True)
    shutil.rmtree(batch, ignore_errors=True)


def run_printed(files: list[dict], batch_size: int) -> None:
    """Fill `printed_pages` in the cached meta.json files that lack it, from WP's own PostScript."""
    import tempfile
    import wp_print_reference as wpr

    def source(f: dict) -> Path | None:
        # WP 6-8 files are printed as they are, older ones as WP itself converted them.
        p = f["cache"] / "xwp.wpd" if f["set"] == "legacy" else f["path"]
        return p if p.is_file() else None

    todo = []
    for f in {f["sha"]: f for f in files}.values():
        m = f["cache"] / "meta.json"
        if m.is_file() and "printed_pages" not in json.loads(m.read_text()) and source(f):
            todo.append(f)
    print(f"printed: {len(files) - len(todo)} done or without a file, {len(todo)} to print", flush=True)
    if not todo:
        return
    if not wpr.ready():
        sys.exit("printed: no printer yet; run  python3 scripts/wp_print_reference.py setup")
    for start in range(0, len(todo), batch_size):
        group = todo[start:start + batch_size]
        with tempfile.TemporaryDirectory(prefix="wp_printed_") as tmp:
            got = wpr.print_files([source(f) for f in group], Path(tmp), timeout=240,
                                  name=f"wordexact_real_print_{os.getpid()}")
            for f in group:
                ps = got[source(f)]
                pages = 0
                if ps is not None:
                    found = re.findall(rb"^%%Pages: (\d+)", ps.read_bytes(), flags=re.M)
                    pages = int(found[-1]) if found else 0
                m = f["cache"] / "meta.json"
                meta = json.loads(m.read_text())
                meta["printed_pages"] = pages
                tmp_meta = f["cache"] / "meta.tmp"
                tmp_meta.write_text(json.dumps(meta, indent=1))
                tmp_meta.replace(m)
                if not pages:
                    print(f"printed: {f['name']}: WP printed nothing", flush=True)
        print(f"printed: {min(start + batch_size, len(todo))}/{len(todo)}", flush=True)


def without_soft_ends(data: bytes) -> bytes:
    """The file without its stored soft line and page ends, so that WP lays out all of it."""
    start = u32(data, 4)
    out = bytearray(data[:start])
    i, n = start, len(data)
    while i < n:
        b, sub = data[i], data[i + 1] if i + 1 < n else 0
        size = 1 if b < 0xD0 else FIXED_LEN.get(b, 1) if b >= 0xF0 else max(u16(data, i + 2), 5)
        if b in (0xCD, 0xCE, 0xCF) or (b == 0xD0 and sub in (1, 2, 3)):
            # The end took the place of a space, also behind another space or a hyphen (checked in WP's
            # print: `end. <CF>second` has two spaces).
            out += b"\x80"
        elif b == 0xD0 and sub in SOFT_ENDS:  # an end without a space
            pass
        elif b in (0xCA, 0xCB, 0x87) or (b == 0xD0 and sub in (4, 5, 6, 0x17, 0x18, 0x19)):
            out += b"\xcc"
        elif b != 0xBC:
            out += data[i:i + size]
        i += size
    if u32(data, 20) == n:
        out[20:24] = len(out).to_bytes(4, "little")
    return bytes(out)


def run_reflow(files: list[dict], wp_cli: Path, display: int, batch_size: int, stall: int, retry: bool) -> None:
    """Have WP lay out WP 6-8 files from scratch."""
    def pending(f: dict) -> bool:
        c = f["cache"]
        if f["set"] == "legacy" or not (c / "xwp.wpd").is_file() or (c / REFLOW).is_file():
            return False
        return retry or not (c / "reflow.failed").is_file()

    todo = [dict(f, reflow=True) for f in {f["sha"]: f for f in files if pending(f)}.values()]
    print(f"reflow: {len(todo)} to do", flush=True)
    if not todo:
        return
    batch = (CACHE / f"_batch_{os.getpid()}").resolve()
    with Xwp(display, batch) as wp:
        for start in range(0, len(todo), batch_size):
            group = todo[start:start + batch_size]
            shutil.rmtree(batch, ignore_errors=True)
            for d in ("in", "out", "cvt"):
                (batch / d).mkdir(parents=True)
            for i, f in enumerate(group, 1):
                (batch / "in" / f"{i}.wp").write_bytes(without_soft_ends(f["path"].read_bytes()))
            first = 1
            while first <= len(group):
                first = run_batch(wp, wp_cli, batch, group, first, stall)
            print(f"reflow: {min(start + batch_size, len(todo))}/{len(todo)}", flush=True)
    shutil.rmtree(batch, ignore_errors=True)


def run_batch(wp: Xwp, wp_cli: Path, batch: Path, group: list[dict], first: int, stall: int) -> int:
    """Run xwp over group[first-1:]; return the next index still to do."""
    (batch / "m.src").write_text(MACRO % (first, len(group)))
    subprocess.run([str(wp_cli), "encode-macro", "--src", str(batch / "m.src"), "--out", str(batch / "m.wcm")],
                   check=True, capture_output=True)
    wp.docker(f"cp /batch/m.wcm /work/m.wcm; exec setarch x86_64 -R /usr/lib/wp8/wpbin/xwp "
              f"-display :{wp.display} -macro /work/m.wcm", detach=True)
    last = time.monotonic()
    try:
        while first <= len(group):
            hit = sorted((batch / "out").glob(f"{first}_*.wpd"))
            f = group[first - 1]
            if hit and hit[0].stat().st_size > 16:
                time.sleep(0.3)  # xwp writes the file in one go; let it finish
                m = re.fullmatch(r"\d+_(\d+)_(-?\d+)\.wpd", hit[0].name)
                store(f, batch, first, "ok", hit[0], int(m[1]), int(m[2]))
                first, last = first + 1, time.monotonic()
                continue
            dead = not wp.alive()
            if dead or time.monotonic() - last > stall:
                store(f, batch, first, "crashed" if dead else "stalled", None, None, None)
                if not dead:
                    wp.shot(f["cache"] / "stall.png")
                print(f"oracle: {f['name']}: xwp {'crashed' if dead else 'stalled'}", flush=True)
                return first + 1
            if time.monotonic() - last > 3 and wp.dismiss_format_dialog():
                time.sleep(1)
            time.sleep(0.15)
        return first
    finally:
        wp.stop()


def store(f: dict, batch: Path, i: int, status: str, saved: Path | None, pages, last_no) -> None:
    c = f["cache"]
    if f.get("reflow"):
        if saved:
            shutil.copyfile(saved, c / REFLOW)
        else:
            (c / "reflow.failed").write_text(status)
        return
    c.mkdir(parents=True, exist_ok=True)
    if saved:
        shutil.copyfile(saved, c / "xwp.wpd")
    for ext in ("wpd", "txt"):
        if (batch / "cvt" / f"{i}.{ext}").is_file():
            shutil.copyfile(batch / "cvt" / f"{i}.{ext}", c / f"cvt.{ext}")
    meta = {"name": f["name"], "sha256": f["sha"], "status": status, "pages": pages, "last_page_number": last_no}
    tmp = c / "meta.tmp"
    tmp.write_text(json.dumps(meta, indent=1))
    tmp.replace(c / "meta.json")


# -------------------------------------------------------------------- compare

FIXED_LEN = {0xF0: 4, 0xF1: 5, 0xF2: 3, 0xF3: 3, 0xF4: 3, 0xF5: 3, 0xF6: 4, 0xF7: 4, 0xF8: 4,
             0xF9: 5, 0xFA: 5, 0xFB: 6, 0xFC: 6, 0xFD: 8, 0xFE: 8}
# Bytes 0x01-0x20 are WP's short forms of these multinational (set 1) characters.
SHORT_CHARS = bytes((35, 34, 37, 36, 31, 30, 27, 33, 29, 77, 76, 39, 38, 45, 41, 40,
                     47, 43, 49, 57, 56, 81, 80, 83, 82, 63, 62, 71, 70, 67, 73, 23))
# Functions whose first prefix ID holds text: headers, notes, comments and Delay Codes.
SUBDOCUMENTS = {(0xD6, k) for k in range(6)} | {(0xD7, 0), (0xD7, 2), (0xD4, 0x1D), (0xD1, 0x15)}
# Single-byte codes WP 8.1 writes as variable-length functions when it saves.
# Subgroups of 0xD0 for ends of lines, columns and pages that WP put in itself.
SOFT_ENDS = (1, 2, 3, 0x14, 0x15, 0x16)
# Characters of set 10 in WP's order, as far as the corpus has them.
CYRILLIC = "".join(c + c.lower() for c in "АБВГДЕЁЖЗИЙКЛМНОПРСТУФХЦЧШЩЪЫЬЭЮЯ") + "ІіЇїЄєҐґ"
LONG_FORMS = {0xC9: "D0.07", 0xBF: "D0.11", 0x8C: "CC"}


def u16(b: bytes, o: int) -> int:
    return int.from_bytes(b[o:o + 2], "little")


def u32(b: bytes, o: int) -> int:
    return int.from_bytes(b[o:o + 4], "little")


class Wpd:
    """A WP 6-8 file read independently of wordexact."""

    def __init__(self, data: bytes):
        self.packets: dict[int, tuple[int, bytes]] = {}
        index = u16(data, 14) or 16
        for k in range(1, u16(data, index + 2)):
            o = index + 14 * k
            size, at = u32(data, o + 6), u32(data, o + 10)
            self.packets[k] = (data[o + 1], data[at:at + size])
        start, end = u32(data, 4), u32(data, 20) if index >= 24 else len(data)
        # What the bytes 01-7F stand for, if the file says so: (character, set) pairs.
        table = next((d for kind, d in self.packets.values() if kind == 0x06), b"")
        self.byte_chars = table[u16(table, 5):u16(table, 5) + 254] if len(table) > 254 else b""
        # Some files have a stray byte after the size given in the header.
        self.main = list(self.codes(data[start:end if start <= end else len(data)]))

    @staticmethod
    def codes(s: bytes):
        """Yield (code, subgroup or None, flags, prefix IDs, non-deletable data)."""
        i, n = 0, len(s)
        while i < n:
            b = s[i]
            if b < 0xD0:
                yield b, None, 0, (), b""
                i += 1
            elif b >= 0xF0:
                size = FIXED_LEN.get(b, 1)
                yield b, None, 0, (), s[i + 1:i + size - 1]
                i += size
            else:
                size = u16(s, i + 2)
                if size < 7 or i + size > n:
                    return
                body = s[i + 4:i + size - 3]
                flags, o, pids = body[0], 1, ()
                if flags & 0x80 and len(body) > 1:
                    pids = tuple(u16(body, 2 + 2 * k) for k in range(body[1]))
                    o = 2 + 2 * body[1]
                yield b, s[i + 1], flags, pids, body[o + 2:o + 2 + u16(body, o)]
                i += size

    def notes(self, pids) -> list:
        for p in pids:
            kind, data = self.packets.get(p, (0, b""))
            if kind == 0x1B:
                return self.notes([u16(data, 2)])
            if kind == 0x08:
                return list(self.codes(data[10:]))
        return []

    def text(self, codes=None, notes=True, depth=0, dates=False) -> str:
        """Characters with every kind of white space and line end as one space each."""
        out = []
        undone, live = 0, False
        for b, sub, _f, pids, nd in self.main if codes is None else codes:
            if b == 0xF1 and nd[:1] in (b"\0", b"\1"):  # text WP keeps only for Undo
                undone = max(0, undone + (1 if nd[0] == 0 else -1))
            elif undone:
                continue
            elif not dates and (b, sub) in ((0xD4, 0x20), (0xD4, 0x2E)):  # date and file name change by themselves
                live = True
                out.append("<date>" if sub == 0x20 else "<file>")
            elif (b, sub) in ((0xD4, 0x21), (0xD4, 0x2F)):
                live = False
            elif live:
                continue
            elif self.byte_chars and 1 <= b < 0x80:
                out.append("\\{1},{0}\\".format(*self.byte_chars[2 * b - 2:2 * b]))
            elif 0x21 <= b < 0x80:
                out.append(chr(b))
            elif 1 <= b <= 0x20:
                out.append(f"\\1,{SHORT_CHARS[b - 1]}\\")
            elif b in (0x80, 0x81, 0xC7, 0xC9, 0xCC, 0xCF, 0xE0) or (b == 0xD0 and sub not in (0x14, 0x15, 0x16)):
                out.append(" ")
            elif b == 0x84:
                out.append("-")
            elif b == 0xF0 and len(nd) == 2:
                out.append(f"\\{nd[1]},{nd[0]}\\")
            elif notes and depth < 4 and (b, sub) in SUBDOCUMENTS:
                out.append(" " + self.text(self.notes(pids), True, depth + 1) + " ")
        return "".join(out)

    def soft_breaks(self) -> collections.Counter:
        """The places of WP's soft line ends, see `break_places`."""
        text, ends = [], []
        undone = hidden = 0
        for b, sub, _f, _pids, nd in self.main:
            if b == 0xF1 and nd[:1] in (b"\0", b"\1"):
                undone = max(0, undone + (1 if nd[0] == 0 else -1))
            elif undone:
                continue
            elif b in (0x8D, 0x8E):  # hidden text, for instance below the end of a fixed row
                hidden = b == 0x8D
            elif hidden:
                continue
            elif 1 <= b < 0x80 and self.byte_chars:
                text.append(self.letter(*self.byte_chars[2 * b - 2:2 * b]))
            elif 1 <= b <= 0x20:
                text.append("§")
            elif b < 0x80:
                text.append(chr(b) if chr(b).isalnum() else "")
            elif b == 0xF0 and len(nd) == 2:
                text.append(self.letter(*nd))
            elif b in (0xCD, 0xCE, 0xCF) or (b == 0xD0 and sub in SOFT_ENDS):
                ends.append(len(text))
        return break_places(text, ends)

    @staticmethod
    def letter(char: int, charset: int) -> str:
        if charset == 0:
            return chr(char) if chr(char).isalnum() else ""
        return CYRILLIC[char] if charset == 10 and char < len(CYRILLIC) else "§"

    def style_has_font(self, pids) -> bool:
        kind, data = self.packets.get(pids[0] if pids else 0, (0, b""))
        return kind != 0x30 or b"\xd4\x1a" in data or b"\xd4\x1b" in data

    def names(self, codes=None, depth=0) -> list[str]:
        """The formatting codes in order, without what cannot matter: prefix IDs and old values."""
        out: list[str] = []
        in_note = in_system_style = False
        at_style_end = foreign_fonts = False  # between DD 00 and DD 01, when the style has no font: WP drops these
        for b, sub, _f, pids, nd in self.main if codes is None else codes:
            if b == 0xDD and sub in (0x00, 0x01):
                foreign_fonts = sub == 0x00 and not self.style_has_font(pids)
            elif foreign_fonts and b == 0xD4 and sub in (0x1A, 0x1B):
                continue
            if at_style_end and (b, sub) == (0xD4, 0x27):
                continue  # from the end of the style, which WP puts there when it opens the file
            at_style_end = (b, sub) in ((0xDD, 0x02), (0xDD, 0x03))
            if in_system_style and (b, sub) != (0xDD, 0x0B):
                continue  # WP's converter leaves it to WP to put these codes in when it opens the file
            in_system_style = False
            if in_note:  # the styled number of a note reference, which WP supplies itself
                in_note = not (b == 0xD7 and sub in (0x01, 0x03))
            elif (b, sub) == (0xDD, 0x0B):
                continue
            elif (b, sub) == (0xDD, 0x0A):  # built-in style of a text area: count what is in it
                kind, data = self.packets.get(pids[0] if pids else 0, (0, b""))
                mark = b"\xdd\x0b\x0a\0\3\0\0\x0a\0\xdd"
                if kind == 0x30 and mark in data and depth < 4:
                    out += self.names(list(self.codes(data[data.index(mark) + len(mark):])), depth + 1)
                in_system_style = nd[2:3] != b"\xff"  # those of the user have their codes
            elif b < 0x82 or b in (0xCF, 0xF0):
                out.append(chr(b) if 0x21 <= b < 0x80 else "x" if b in range(1, 0x21) or b == 0xF0 else " ")
            elif sub is None:
                out.append(LONG_FORMS.get(b, f"{b:02X}") + (f":{nd.hex()}" if nd else ""))
            else:
                if (b, sub) == (0xD0, 0x1A):  # WP 6.0 has one code for all hard column ends
                    sub = 0x07
                if (b, sub) == (0xE0, 0x10):  # wordexact keeps one plain tab for E0.10 and E0.11
                    sub = 0x11
                out.append(f"{b:02X}.{sub:02X}" + self.value(b, sub, nd))
                if (b, sub) in SUBDOCUMENTS and depth < 4:
                    out += self.names(self.notes(pids), depth + 1)
                in_note = (b, sub) in ((0xD7, 0x00), (0xD7, 0x02))
        return out

    @staticmethod
    def value(b: int, sub: int, nd: bytes) -> str:
        """The part of a function's data that says what it does."""
        if b in (0xD1, 0xD2, 0xD3, 0xD9) or (b, sub) in ((0xD4, 0x02), (0xD4, 0x03), (0xD4, 0x18)):
            if (b, sub) == (0xD1, 0x11):
                return ":" + nd[3:7].hex()
            if (b, sub) == (0xD1, 0x03):
                return ":" + nd[7:8].hex()
            if (b, sub) == (0xD3, 0x12):  # bytes 3 and 4 are the prefix ID of the font
                return ":" + nd[5:120].hex()
            return ":" + nd[:120].hex()
        if (b, sub) == (0xD4, 0x1B):
            return ":" + nd[:2].hex()
        return ""


def break_places(text: list[str], ends: list[int]) -> collections.Counter:
    """Each line end as the 20 letters before and the 8 after it."""
    joined, at = "".join(text), [0]
    for piece in text:
        at.append(at[-1] + len(piece))
    return collections.Counter((joined[max(0, at[e] - 20):at[e]], joined[at[e]:at[e] + 8]) for e in ends if at[e])


def our_soft_breaks(layout: dict) -> collections.Counter:
    text, ends = [], []
    for page in layout["pages"]:
        for line in page["lines"]:
            text += ["" if c == "\xa0" or (c < "\x80" and not c.isalnum()) else c if c < "\x80" or c in CYRILLIC else "§"
                     for c in line["text"]]
            if line["ended_by"].startswith("Soft"):
                ends.append(len(text))
    return break_places(text, ends)


def squeeze(s: str) -> str:
    """One space for any white space, none after a hyphen, where WP may break the line or not."""
    return " ".join(s.split()).replace("- ", "-")


def first_difference(a: str, b: str) -> str:
    k = next((i for i, (x, y) in enumerate(zip(a, b)) if x != y), min(len(a), len(b)))
    return f"@{k}: {a[max(0, k - 15):k + 25]!r} / WP {b[max(0, k - 15):k + 25]!r}"


def gaps(names: list[str]) -> tuple[str, list[list[str]]]:
    """Split a code list into its letters and the codes before each of them."""
    letters, out = [], [[]]
    for n in names:
        if len(n) == 1 and n != " ":
            letters.append(n)
            out.append([])
        elif n != " ":
            out[-1].append(n)
    return "".join(letters), out


def as_opened(names: list[str]) -> list[str]:
    """What is left of the codes when WP opens the file its converter wrote: attributes switched on and
    off, or off and on, with nothing between go, and returns WP puts in front of some codes come.
    wordexact's import does both, WP's converter does neither."""
    out: list[str] = []
    for n in names:
        if out and {n[:3], out[-1][:3]} == {"F2:", "F3:"} and n[3:] == out[-1][3:]:
            out.pop()
        elif n != "B9":
            out.append(n)
    return out


def code_differences(ours: list[str], wps: list[str]) -> tuple[int, int, collections.Counter]:
    """(WP's codes, codes equal at the same letter, what is missing `-` or extra `+`)."""
    ta, ga = gaps(ours)
    tb, gb = gaps(wps)
    if ta != tb:  # align the letters first
        match = difflib.SequenceMatcher(None, ta, tb, autojunk=False) if len(ta) < 4000 else None
        if match is None:
            return sum(map(len, gb)), 0, collections.Counter({"(text differs)": 1})
        pairs = [(m.a + i, m.b + i) for m in match.get_matching_blocks() for i in range(m.size)]
        ga, gb = [ga[a] for a, _ in pairs], [gb[b] for _, b in pairs]
    total = same = 0
    diff: collections.Counter = collections.Counter()
    for a, b in zip(ga, gb):
        ca, cb = collections.Counter(a), collections.Counter(b)
        total += len(b)
        same += sum((ca & cb).values())
        for sign, d in (("+", ca - cb), ("-", cb - ca)):
            for k, n in d.items():
                diff[sign + k] += n
    return total, same, diff


def run_json(cli: Path, *args: str) -> dict:
    r = subprocess.run([str(cli), *args], capture_output=True, timeout=300)
    if r.returncode:
        raise RuntimeError(r.stderr.decode("utf-8", "replace").strip().splitlines()[0][:200])
    return json.loads(r.stdout)


def compare_one(f: dict, cli: Path, tmp: Path) -> dict:
    cache = f["cache"]
    meta = json.loads((cache / "meta.json").read_text()) if (cache / "meta.json").exists() else {}
    row = {"set": f["set"], "kind": f["kind"], "name": f["name"], "wp": meta.get("status", "missing")}
    path = f["path"]
    wp_file = cache / "xwp.wpd"
    if f["set"] == "legacy":
        path = tmp / (f["sha"][:16] + ".wpd")
        wp_file = cache / "cvt.wpd"
        # A Date code of a WP 5.x file becomes the date of the conversion. WP's side was made on
        # the day `cvt.wpd` was written; ours takes the same day, so the result does not depend
        # on the day of the comparison.
        day = []
        if wp_file.exists():
            made = datetime.datetime.fromtimestamp(wp_file.stat().st_mtime, datetime.timezone.utc)
            day = ["--fixed-date", made.strftime("%Y-%m-%d")]
        try:
            run_json(cli, "convert", "--in", str(f["path"]), "--out", str(path), "--to", "wpd", *day)
        except (RuntimeError, subprocess.TimeoutExpired, ValueError) as e:
            row["import_error"] = str(e)
            return row
    try:
        info = run_json(cli, "inspect", "--wpd", str(path))
        lay = run_json(cli, "layout", "--wpd", str(path))
    except (RuntimeError, subprocess.TimeoutExpired, ValueError) as e:
        row["import_error"] = str(e)
        return row
    row["pages"] = lay.get("total_pages") or len(lay.get("pages", []))
    # WP's own window and its PostScript disagree on some files (printer metrics); accept either.
    row["wp_pages"] = [n for n in (meta.get("pages"), meta.get("printed_pages")) if n]
    if row["wp_pages"]:
        row["pages_equal"] = row["pages"] in row["wp_pages"]
    raw = collections.Counter(re.findall(r"\[(?:Var|Fixed):[^\]]*\]|\[0x[0-9A-F]+\]", info["reveal_codes"]))
    row["raw_codes"] = dict(raw)
    ours = Wpd(path.read_bytes())
    count = collections.Counter(b for b, *_ in ours.main)
    row["merge_codes"] = count[0xDE]
    if f["set"] != "legacy":
        # Boxes and lines of the main text that the layout leaves out.
        row["graphics_missing"] = lay["graphics_codes_not_shown"]
    # WP laid out imported files itself when it opened them.
    laid_out = cache / ("xwp.wpd" if f["set"] == "legacy" else REFLOW)
    if laid_out.exists():
        wp_breaks, our_breaks = Wpd(laid_out.read_bytes()).soft_breaks(), our_soft_breaks(lay)
        row["breaks"] = sum(wp_breaks.values())
        row["our_breaks"] = sum(our_breaks.values())
        row["breaks_equal"] = sum((wp_breaks & our_breaks).values())
    if not wp_file.exists():
        return row
    wp = Wpd(wp_file.read_bytes())
    if f["set"] == "legacy":
        row["graphics_missing"] = sum(b == 0xDF for b, *_ in wp.main) - count[0xDF]
        a, b = squeeze(ours.text()), squeeze(wp.text())
        total, same, diff = code_differences(as_opened(ours.names()), as_opened(wp.names()))
        row["codes"], row["codes_equal"], row["code_diff"] = total, same, dict(diff.most_common(40))
    else:
        a, b = squeeze(shown_text(ours, info)), squeeze(wp.text(notes=False))
    row["text_equal"] = a == b
    if a != b:
        row["text_ratio"] = round(difflib.SequenceMatcher(None, a.split(), b.split(), autojunk=False).ratio(), 4)
        row["text_diff"] = first_difference(a, b)
    return row


def shown_text(ours: Wpd, info: dict) -> str:
    """wordexact's own reading of a WP 6-8 file, spelled like `Wpd.text`."""
    plain = ours.text(notes=False)
    letters = [c for c in info["plain_text"] if c > " " and c < "\x7f"]
    spelled = ours.text(notes=False, dates=True)
    want, special = re.subn(r"\\\d+,\d+\\", "", spelled)
    want = [c for c in want if c > " "]
    # Some characters of the WP sets are also ASCII, for instance the comma of the symbol sets.
    rest = iter(letters)
    same = all(c in rest for c in want) and len(letters) - len(want) <= special
    return plain if same else info["plain_text"]


def compare(files: list[dict], args) -> int:
    # Beside the report, so that comparisons of several builds at once do not share it.
    tmp = args.out.resolve().parent / f"{args.out.stem}_ours"
    tmp.mkdir(parents=True, exist_ok=True)
    cli = args.wp_cli.resolve()
    with ThreadPoolExecutor(args.jobs) as pool:
        rows = list(pool.map(lambda f: compare_one(f, cli, tmp), files))
    summary = {}
    for st in args.sets:
        r = [x for x in rows if x["set"] == st]
        if not r:
            continue
        judged = [x for x in r if "text_equal" in x]
        paged = [x for x in r if "pages_equal" in x]
        raw: collections.Counter = collections.Counter()
        diff: collections.Counter = collections.Counter()
        for x in r:
            raw.update(x.get("raw_codes", {}))
            diff.update(x.get("code_diff", {}))
        summary[st] = {
            "files": len(r),
            "import_errors": sum("import_error" in x for x in r),
            "text_judged": len(judged),
            "text_equal": sum(x["text_equal"] for x in judged),
            "pages_judged": len(paged),
            "pages_equal": sum(x["pages_equal"] for x in paged),
            **{k: sum(x.get(k, 0) for x in r) for k in ("breaks", "our_breaks", "breaks_equal")},
            "graphics_missing": sum(x.get("graphics_missing", 0) for x in r),
            "merge_codes": sum(x.get("merge_codes", 0) for x in r),
            "raw_codes": sum(raw.values()),
            "raw_top": raw.most_common(60),
        }
        if st == "legacy":
            summary[st]["codes"] = sum(x.get("codes", 0) for x in r)
            summary[st]["codes_equal"] = sum(x.get("codes_equal", 0) for x in r)
            summary[st]["code_diff_top"] = diff.most_common(60)
    args.out.write_text(json.dumps({"summary": summary, "files": rows}, indent=1, ensure_ascii=False) + "\n")
    cols = ("files", "import_errors", "text_equal", "text_judged", "pages_equal", "pages_judged",
            "breaks_equal", "breaks", "our_breaks",
            "codes_equal", "codes", "raw_codes", "graphics_missing", "merge_codes")
    print(f"{'set':9}" + "".join(f"{c:>17}" for c in cols))
    for st, v in summary.items():
        print(f"{st:9}" + "".join(f"{v.get(c, '-'):>17}" for c in cols))
    print(f"report: {args.out}")
    return 0


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("step", choices=("oracle", "printed", "compare"))
    ap.add_argument("--sets", nargs="+", choices=SETS, default=list(SETS))
    ap.add_argument("--only", help="regular expression on file names")
    ap.add_argument("--wp-cli", type=Path, default=REPO_ROOT / "target/release/wp-cli")
    ap.add_argument("--display", type=int, default=98, help="free X display number for Xvfb")
    ap.add_argument("--batch", type=int, default=50, help="files per xwp session")
    ap.add_argument("--stall", type=int, default=60, help="seconds without progress before xwp is restarted")
    ap.add_argument("--retry", action="store_true", help="oracle: try files again that stalled or crashed")
    ap.add_argument("--jobs", type=int, default=2)
    ap.add_argument("--shard", metavar="I/N", help="oracle, printed: do only part I (1..N) of the files, so that N runs "
                    "with displays of their own can share the work")
    ap.add_argument("--out", type=Path, default=CACHE / "report.json")
    args = ap.parse_args()
    files = [f for f in collect(args.sets) if not args.only or re.search(args.only, f["name"])]
    if not files:
        sys.exit("no files: run scripts/fetch_wpd_corpus.py --from-release and scripts/setup_reference.sh")
    if args.shard:
        if args.step == "compare":
            ap.error("--shard is for oracle and printed")
        part, parts = (int(x) for x in args.shard.split("/"))
        if not 1 <= part <= parts:
            ap.error("--shard I/N needs 1 <= I <= N")
        # By content, so that two copies of a file are never in two parts.
        order = {sha: i for i, sha in enumerate(sorted({f["sha"] for f in files}))}
        files = [f for f in files if order[f["sha"]] % parts == part - 1]
    if args.step == "oracle":
        run_oracle(files, args.wp_cli.resolve(), args.display, args.batch, args.stall, args.retry)
        run_reflow(files, args.wp_cli.resolve(), args.display, args.batch, args.stall, args.retry)
    if args.step in ("oracle", "printed"):
        run_printed(files, args.batch)
        return 0
    return compare(files, args)


if __name__ == "__main__":
    sys.exit(main())
