#!/usr/bin/env python3
"""Genuine WordPerfect 8.1 PostScript as the print reference.

WP 8.1 for Linux prints through its Print Manager (`xwppmgr`), which does not
start on a current kernel (cause and remedy in docs/re/09-postscript-pdf-export.md,
section 1). This script

  setup   makes a private copy of `xwppmgr` with one byte changed, under the
          gitignored `reference/print/`, and creates the printer "Passthru
          PostScript" with destination Disk once, in live `xwp` under Xvfb. The
          two settings files WP writes are kept in `reference/print/wprc/`.
  print   prints `.wpd` files to PostScript with `wprint`, headless (no X, no
          Print Manager), and reports `%%Pages` and the text runs.
  parse   reports the same for a PostScript file printed earlier.

Nothing under `reference/` is ever committed: the copy of `xwppmgr`, the
settings and the PostScript (it holds bitmaps of Corel's fonts) stay local.

Positions are in WPU (1/1200 inch): x from the left edge of the paper, y of the
baseline from the top edge.

Examples:
  python3 scripts/wp_print_reference.py setup --display 220
  python3 scripts/wp_print_reference.py print tests/fixtures/phase2_gate.wpd --out /tmp/ps
  python3 scripts/wp_print_reference.py print a.wpd --json
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
REF = REPO_ROOT / "reference"
SYSROOT = REF / "sysroot"
PRINT_DIR = REF / "print"
PATCHED = PRINT_DIR / "xwppmgr"
WPRC = PRINT_DIR / "wprc"
SETTINGS = (".wpc8x.set", "passpost.prs")
DOCKER_IMAGE = "debian:bookworm-slim"
PRINTER = "Passthru PostScript"
TYPE1_INSIDE = "/usr/X11R6/lib/X11/fonts/Type1"
SHLIB_INSIDE = "/usr/lib/wp8/shlib10"

# The one changed byte: the displacement of a conditional jump after the first
# `malloc`, so that a failed first request is tried again (docs/re/09, section 1).
PATCH_OFFSET, PATCH_OLD, PATCH_NEW = 0xDE6A3, 0x14, 0xF0
XWPPMGR_SHA256 = "28df2bb03b73413e3e1fb9f04f122dd2d1a8527ac2261c697f455c8ff58ae267"


def sysroot() -> Path:
    s = SYSROOT.resolve()
    if not (s / "usr/lib/wp8/shbin10/wprint").is_file():
        sys.exit("reference/sysroot is missing: run scripts/setup_reference.sh and scripts/run_wp81_xvfb.sh --setup-only")
    return s


def docker_args(name: str, mounts: list[tuple[Path, str, str]], env: dict[str, str]) -> list[str]:
    s = sysroot()
    cmd = ["docker", "run", "--name", name,
           "--security-opt", "seccomp=unconfined",  # setarch -R: libc5 needs no ASLR
           "--user", f"{os.getuid()}:{os.getgid()}", "-w", "/work",
           "--tmpfs", "/work:rw,mode=1777", "--tmpfs", "/home/wp:rw,mode=1777",
           "-v", f"{s}/lib/ld-linux.so.1.9.11:/lib/ld-linux.so.1:ro",
           "-v", f"{s}/usr/lib/wp8:/usr/lib/wp8:ro",
           "-v", f"{s}/usr/lib/libc5-compat:/usr/lib/libc5-compat:ro",
           "-v", f"{s}/usr/X11R6:/usr/X11R6:ro",
           "-e", "HOME=/work", "-e", "USER=root", "-e", "LANG=C", "-e", "LC_ALL=C",
           "-e", "PATH=/usr/lib/wp8/wpbin:/usr/lib/wp8/shbin10:/usr/bin:/bin",
           "-e", "LD_LIBRARY_PATH=/usr/lib/wp8/wpbin:/usr/lib/wp8/shlib10:/usr/lib/libc5-compat:/lib:/usr/lib"]
    for host, inside, mode in mounts:
        cmd += ["-v", f"{host}:{inside}:{mode}"]
    for k, v in env.items():
        cmd += ["-e", f"{k}={v}"]
    return cmd


# ---------------------------------------------------------------------- setup


def make_patched_copy() -> Path:
    src = sysroot() / "usr/lib/wp8/shbin10/xwppmgr"
    data = bytearray(src.read_bytes())
    if hashlib.sha256(data).hexdigest() != XWPPMGR_SHA256:
        sys.exit(f"{src}: not the xwppmgr of WP 8.1 build 8.1-12; the patch offset is not known for it")
    assert data[PATCH_OFFSET] == PATCH_OLD
    data[PATCH_OFFSET] = PATCH_NEW
    PRINT_DIR.mkdir(parents=True, exist_ok=True)
    if not PATCHED.is_file() or PATCHED.read_bytes() != bytes(data):
        PATCHED.write_bytes(data)
        PATCHED.chmod(0o755)
    return PATCHED


class Gui:
    """Mouse and keys for the dialogs of one xwp on one Xvfb (no window manager)."""

    def __init__(self, display: int, shots: Path | None):
        self.env = dict(os.environ, DISPLAY=f":{display}")
        self.shots, self.n = shots, 0

    def xdo(self, *args: str) -> str:
        return subprocess.run(["xdotool", *args], env=self.env, capture_output=True, text=True).stdout

    def window(self, title: str, timeout: float = 40.0) -> tuple[int, int]:
        """Wait for a visible window with exactly this title; return its position."""
        end = time.monotonic() + timeout
        while time.monotonic() < end:
            for w in self.xdo("search", "--onlyvisible", "--name", f"^{title}").split():
                geo = self.xdo("getwindowgeometry", w)
                m = re.search(r"Position: (-?\d+),(-?\d+)", geo)
                if m:
                    time.sleep(1.0)  # let Motif finish drawing and take the grab
                    return int(m[1]), int(m[2])
            time.sleep(0.3)
        self.shot("timeout")
        sys.exit(f"setup: window '{title}' did not appear (screenshots in {self.shots})")

    def gone(self, title: str, timeout: float = 40.0) -> None:
        end = time.monotonic() + timeout
        while time.monotonic() < end:
            if not self.xdo("search", "--onlyvisible", "--name", f"^{title}").split():
                time.sleep(0.5)
                return
            time.sleep(0.3)
        self.shot("timeout")
        sys.exit(f"setup: window '{title}' did not close (screenshots in {self.shots})")

    def click(self, title: str, x: int, y: int) -> None:
        wx, wy = self.window(title)
        self.xdo("mousemove", str(wx + x), str(wy + y), "click", "1")
        time.sleep(0.8)
        self.shot(title)

    def shot(self, label: str) -> None:
        if self.shots:
            self.n += 1
            name = re.sub(r"\W+", "_", label)
            subprocess.run(["import", "-window", "root", str(self.shots / f"{self.n:02d}_{name}.png")],
                           env=self.env, capture_output=True)


def setup(display: int, keep_shots: Path | None) -> None:
    patched = make_patched_copy()
    s = sysroot()
    name = f"wordexact_print_setup_{os.getpid()}"
    out = Path(tempfile.mkdtemp(prefix="wp_print_setup_"))
    out.chmod(0o777)
    if keep_shots:
        keep_shots.mkdir(parents=True, exist_ok=True)
    x11 = "/usr/share/fonts/X11"
    fp = ",".join([f"{x11}/misc", f"{x11}/75dpi", f"{x11}/100dpi", f"{x11}/Type1",
                   f"{s}/usr/lib/wp8/shlib10/fonts", f"{s}/usr/X11R6/lib/X11/fonts/Type1"])
    xvfb = subprocess.Popen(["Xvfb", f":{display}", "-screen", "0", "1024x768x24", "-dpi", "100", "-ac", "-fp", fp],
                            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        time.sleep(1.5)
        if xvfb.poll() is not None:
            sys.exit(f"Xvfb :{display} did not start; choose another --display")
        cmd = docker_args(name, [(Path("/tmp/.X11-unix"), "/tmp/.X11-unix", "rw"), (out, "/out", "rw"),
                                 (patched.resolve(), "/usr/lib/wp8/shbin10/xwppmgr", "ro")],
                          {"DISPLAY": f":{display}"})
        cmd[2:2] = ["-d", "--rm"]
        subprocess.run(cmd + [DOCKER_IMAGE, "sh", "-c",
                              f"exec setarch x86_64 -R /usr/lib/wp8/wpbin/xwp -display :{display}"],
                       check=True, capture_output=True)
        g = Gui(display, keep_shots)
        doc = r"WordPerfect - \["
        wx, wy = g.window(doc, 60)
        time.sleep(3)
        g.xdo("mousemove", str(wx + 400), str(wy + 400), "key", "F5")  # File > Print
        g.click("Print$", 299, 36)                    # Select...
        g.click("Select Printer$", 437, 266)          # Printer Create/Edit...  (starts xwppmgr)
        g.click("Printer Create/Edit$", 530, 52)      # Add...
        g.click("Add Printer Driver$", 215, 338)      # Search/Selection field
        g.xdo("type", "--delay", "80", PRINTER)
        time.sleep(1.5)
        g.click("Add Printer Driver$", 65, 166)       # first row of the list, now the driver
        g.click("Add Printer Driver$", 35, 426)       # OK
        g.click("Create Printer$", 33, 78)            # OK: passpost.prs
        g.gone("Add Printer Driver$", 90)
        g.click("Printer Create/Edit$", 530, 84)      # Setup...
        g.click("Printer Setup$", 435, 309)           # Destination...
        g.click("Select Destination$", 39, 88)        # Disk
        g.click("Select Destination$", 34, 328)       # OK
        g.click("Destination Filename$", 34, 67)      # OK: <doc>.dsk
        g.gone("Select Destination$")
        g.click("Printer Setup$", 34, 387)            # OK
        g.gone("Printer Setup$")
        g.click("Printer Create/Edit$", 34, 294)      # OK: writes .wpc8x.set
        g.gone("Printer Create/Edit$")
        time.sleep(1)
        subprocess.run(["docker", "exec", name, "sh", "-c",
                        "cp /work/.wprc/.wpc8x.set /work/.wprc/passpost.prs /out/ && chmod 644 /out/.wpc8x.set /out/passpost.prs"],
                       capture_output=True)
        missing = [f for f in SETTINGS if not (out / f).is_file() or (out / f).stat().st_size == 0]
        if missing:
            g.shot("failed")
            sys.exit(f"setup: WP did not write {missing}")
        WPRC.mkdir(parents=True, exist_ok=True)
        for f in SETTINGS:
            shutil.copyfile(out / f, WPRC / f)
    finally:
        subprocess.run(["docker", "rm", "-f", name], capture_output=True)
        xvfb.terminate()
        xvfb.wait()
        shutil.rmtree(out, ignore_errors=True)
    print(f"setup: printer '{PRINTER}' (destination Disk) stored in {WPRC}")


def ready() -> bool:
    return all((WPRC / f).is_file() for f in SETTINGS)


# ---------------------------------------------------------------------- print

PRINT_SH = r"""mkdir -p /work/.wprc && cp /wprc/.wpc8x.set /wprc/passpost.prs /work/.wprc/ || exit 9
for f in /in/*; do b=$(basename "$f"); cp "$f" /work/j.wpd; rm -f /work/j.wpd.dsk
timeout %d setarch x86_64 -R /usr/lib/wp8/shbin10/wprint -w -P "%s" /work/j.wpd >/dev/null 2>&1
[ -s /work/j.wpd.dsk ] && cp /work/j.wpd.dsk "/out/$b.ps"
echo "$b" >> /out/.done
done"""


def print_files(files: list[Path], out_dir: Path, timeout: int = 300, name: str | None = None,
                type1_dir: Path | None = None, shlib_dir: Path | None = None) -> dict[Path, Path | None]:
    """Print each file with WP; returns the PostScript file for each, or None when WP gave none.

    The PostScript is written to `out_dir` as `<n>.ps`, n counting from 1 in the order given.
    """
    if not ready():
        sys.exit("no printer settings: run  python3 scripts/wp_print_reference.py setup  once")
    out_dir.mkdir(parents=True, exist_ok=True)
    name = name or f"wordexact_print_{os.getpid()}"
    work = Path(tempfile.mkdtemp(prefix="wp_print_"))
    try:
        for d in ("in", "out"):
            (work / d).mkdir()
            (work / d).chmod(0o777)
        width = len(str(len(files)))
        for i, f in enumerate(files, 1):
            shutil.copyfile(f, work / "in" / f"{i:0{width}d}")
        mounts = [(work / "in", "/in", "ro"), (work / "out", "/out", "rw"), (WPRC.resolve(), "/wprc", "ro")]
        if type1_dir is not None:
            # WP reads its Type 1 faces from this one directory; another one takes its place.
            mounts.append((type1_dir.resolve(), TYPE1_INSIDE, "ro"))
        if shlib_dir is not None:
            # A copy of shlib10 whose wp.drs (the font list `wpfi` writes) names other faces.
            mounts.append((shlib_dir.resolve(), SHLIB_INSIDE, "ro"))
        cmd = docker_args(name, mounts, {})
        cmd.insert(2, "--rm")
        subprocess.run(["docker", "rm", "-f", name], capture_output=True)
        run = subprocess.run(cmd + [DOCKER_IMAGE, "sh", "-c", PRINT_SH % (timeout, PRINTER)],
                             capture_output=True, text=True, timeout=timeout * len(files) + 120)
        # "WP printed nothing" is only true for a file WP was given: a container that did not
        # start or stopped early must not be read as empty print jobs.
        done_file = work / "out" / ".done"
        done = set(done_file.read_text().split()) if done_file.is_file() else set()
        if len(done) < len(files):
            sys.exit(f"print: the WP container handled {len(done)} of {len(files)} files "
                     f"(exit {run.returncode}): {run.stderr.strip()[-300:]}")
        result: dict[Path, Path | None] = {}
        for i, f in enumerate(files, 1):
            ps = work / "out" / f"{i:0{width}d}.ps"
            if ps.is_file():
                dest = out_dir / f"{i:0{width}d}.ps"
                shutil.copyfile(ps, dest)
                result[f] = dest
            else:
                result[f] = None
        return result
    finally:
        subprocess.run(["docker", "rm", "-f", name], capture_output=True)
        shutil.rmtree(work, ignore_errors=True)


# ---------------------------------------------------------------------- parse

_STR = re.compile(rb"\((?:\\.|[^\\()])*\)")
_ESC = re.compile(rb"\\([0-7]{1,3}|.)", re.S)
_GLYPH = re.compile(
    rb"/(\d+) \{(\d+) (\d+) true\[0\.25 0 0 -0\.25 (-?\d+) (-?\d+) \]\s*\{<([0-9A-Fa-f\s]*)>\}\s*imagemask\}def end\s*"
    rb"Encoding \d+ /\d+ put Widths \d+ \[(-?[\d.]+) ")
_WIDTH = re.compile(rb"Encoding (\d+) /\d+ put Widths \d+ \[(-?[\d.]+) ")


def ps_string(raw: bytes) -> bytes:
    def one(m: re.Match) -> bytes:
        e = m.group(1)
        if e[:1].isdigit():
            return bytes([int(e, 8) & 255])
        return {b"n": b"\n", b"r": b"\r", b"t": b"\t", b"b": b"\b", b"f": b"\f", b"\n": b""}.get(e, e)
    return _ESC.sub(one, raw[1:-1])


def parse_fonts(data: bytes) -> dict[str, dict]:
    """The Type 3 fonts of WP's PostScript: per font the glyphs by character code.

    A glyph is {"w", "h": bitmap size in 300 dpi pixels, "left": pixel column of the first
    bitmap column relative to the origin, "top": rows from the top of the bitmap down to the
    baseline, "rows": hex rows (bits from the left, padded to bytes), "adv": advance in WPU}.
    """
    fonts: dict[str, dict] = {}
    for m in re.finditer(rb"^/(\S+)\s+findfont begin\s*$(.*?)^end\s*$", data, flags=re.M | re.S):
        font = fonts.setdefault(m.group(1).decode("latin-1"), {"glyphs": {}, "adv": {}})
        body = m.group(2)
        for w in _WIDTH.finditer(body):
            font["adv"][int(w.group(1))] = int(float(w.group(2)))
        for g in _GLYPH.finditer(body):
            code, w, h = int(g.group(1)), int(g.group(2)), int(g.group(3))
            hexs = re.sub(rb"\s+", b"", g.group(6)).decode("ascii").upper()
            stride = 2 * ((w + 7) // 8)
            rows = [hexs[i:i + stride] for i in range(0, stride * h, stride)]
            font["glyphs"][code] = {"w": w, "h": h, "left": -int(g.group(4)), "top": int(g.group(5)),
                                    "rows": rows, "adv": int(float(g.group(7)))}
    return fonts


def parse_ps(data: bytes) -> dict:
    """Page count, fonts and text runs of a PostScript file printed by WP 8.1."""
    m = re.search(rb"^%%Pages: (\d+)", data, flags=re.M)
    fonts = parse_fonts(data)
    start = data.find(b"%%EndSetup")
    pages = []
    for chunk in re.split(rb"^%%Page: .*$", data[start:], flags=re.M)[1:]:
        height = 13200
        font, size, x, y = "", 0, 0, 0
        runs = []
        for ln in chunk.split(b"\n"):
            ln = ln.strip()
            co = re.fullmatch(rb"\d+ (\d+) (\d+) co", ln)
            if co:
                height = int(co.group(1))
                continue
            mv = re.fullmatch(rb"(-?\d+) (-?\d+) m", ln)
            if mv:
                x, y = int(mv.group(1)), int(mv.group(2))
                continue
            ff = re.search(rb"/(\S+) findfont setfont/psz (\d+) def", ln)
            if ff:
                font, size = ff.group(1).decode("latin-1"), int(ff.group(2))
            rest = ln
            # A line holds strings with their operators; operands before a string are numbers.
            for s in _STR.finditer(ln):
                op = re.match(rb"\)\s*(AW|S|A|W)\b", ln[s.end() - 1:])
                if not op:
                    continue
                raw = ps_string(s.group(0))
                pre = ln[:s.start()].split()
                nums = []
                while pre and re.fullmatch(rb"-?[\d.]+", pre[-1]):
                    nums.insert(0, float(pre.pop()))
                adv = fonts.get(font, {}).get("adv", {})
                width = sum(adv.get(c, 0) for c in raw)
                kind = op.group(1)
                # ashow: ax ay (text)A; widthshow: cx cy char (text)W; awidthshow: cx cy char ax ay (text)AW
                if kind == b"A" and len(nums) >= 2:
                    width += int(nums[-2] * len(raw))
                elif kind == b"W" and len(nums) >= 3:
                    width += int(nums[-3] * raw.count(bytes([int(nums[-1])])))
                elif kind == b"AW" and len(nums) >= 5:
                    width += int(nums[-5] * raw.count(bytes([int(nums[-3])])) + nums[-2] * len(raw))
                runs.append({"x": x, "y": height - y, "text": raw.decode("cp1252", "replace"), "codes": list(raw),
                             "font": font, "size": size, "width": width})
                x += width
            hm = re.fullmatch(rb"(-?\d+) h", rest)
            if hm:
                x += int(hm.group(1))
        pages.append({"height": height, "runs": runs})
    return {"pages": int(m.group(1)) if m else len(pages), "page_list": pages, "fonts": fonts}


def report(ps: Path | None, as_json: bool, with_fonts: bool) -> dict:
    if ps is None:
        return {"pages": 0, "error": "WP printed nothing"}
    info = parse_ps(ps.read_bytes())
    info["postscript"] = str(ps)
    if not with_fonts:
        info.pop("fonts")
    if not as_json:
        print(f"{ps}: %%Pages {info['pages']}")
        for n, page in enumerate(info["page_list"], 1):
            for r in page["runs"]:
                print(f"  p{n} x={r['x']:5d} y={r['y']:5d} {r['font']}/{r['size']} {r['text']!r}")
    return info


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="step", required=True)
    s = sub.add_parser("setup", help="patched private xwppmgr and the printer, once")
    s.add_argument("--display", type=int, default=97, help="free X display number for Xvfb")
    s.add_argument("--shots", type=Path, help="directory for a screenshot after every click")
    s.add_argument("--force", action="store_true", help="create the printer again")
    p = sub.add_parser("print", help="print .wpd files with WP and report pages and text runs")
    p.add_argument("files", nargs="+", type=Path)
    p.add_argument("--out", type=Path, help="directory for the PostScript (default: a temporary one)")
    p.add_argument("--timeout", type=int, default=300, help="seconds per file")
    q = sub.add_parser("parse", help="report pages and text runs of WP PostScript files")
    q.add_argument("files", nargs="+", type=Path)
    for x in (p, q):
        x.add_argument("--json", action="store_true")
        x.add_argument("--fonts", action="store_true", help="with --json: include the glyph bitmaps")
    args = ap.parse_args()
    if args.step == "setup":
        if ready() and not args.force:
            make_patched_copy()
            print(f"setup: already done ({WPRC}); use --force to repeat")
            return 0
        setup(args.display, args.shots)
        return 0
    if args.step == "parse":
        out = {str(f): report(f, args.json, args.fonts) for f in args.files}
    else:
        tmp = None if args.out else Path(tempfile.mkdtemp(prefix="wp_ps_"))
        got = print_files(args.files, args.out or tmp, args.timeout)
        out = {str(f): report(ps, args.json, args.fonts) for f, ps in got.items()}
        if tmp:
            shutil.rmtree(tmp, ignore_errors=True)
    if args.json:
        print(json.dumps(out, indent=1, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    sys.exit(main())
