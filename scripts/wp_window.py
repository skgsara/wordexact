#!/usr/bin/env python3
"""Pictures of WP 8.1's window, a whole page at a time, as the reference for the canvas.

One xwp runs on an Xvfb that is tall enough for a page. A PerfectScript macro opens
each file, goes to the pages asked for and waits; this script then takes a picture and
cuts out the document area. The pictures are kept, by the file's SHA-256, zoom and
page, in the gitignored `reference/canvas_work/window/`. Nothing of it is committed: the
letters are bitmaps of Corel's fonts.

  python3 scripts/wp_window.py tests/fixtures/phase2_gate.wpd --pages 2
  python3 scripts/wp_window.py a.wpd --zoom 75 150 --display 111

`capture()` returns {(file, zoom, page): PNG path}.
"""
from __future__ import annotations

import argparse
import hashlib
import os
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import compare_real_files as C  # noqa: E402

KEPT = C.REPO_ROOT / "reference" / "canvas_work" / "window"
WIDTH, HEIGHT = 1400, 1900
# The document area of a window at the upper left corner of the screen: first column and row, width
# and height. WP makes its window this large itself; it does not survive being made larger.
AREA = (6, 99, 850, 997)

STEP = """FileSave ("/batch/out/{n}a.wpd"; WordPerfect_60!; Yes!)
Wait ({tenths})
PosLineDown ()
PosLineEnd ()
FileSave ("/batch/out/{n}b.wpd"; WordPerfect_60!; Yes!)
Wait ({tenths})
PosLineUp ()"""


def key(path: Path, zoom: int, page: int, reveal: bool) -> Path:
    sha = hashlib.sha256(Path(path).read_bytes()).hexdigest()[:16]
    return KEPT / f"{sha}_{zoom}_{page}{'_rc' if reveal else ''}.png"


class Window(C.Xwp):
    def __enter__(self):
        x11, s = "/usr/share/fonts/X11", C.SYSROOT
        fp = ",".join([f"{x11}/misc", f"{x11}/75dpi", f"{x11}/100dpi", f"{x11}/Type1",
                       f"{s}/usr/lib/wp8/shlib10/fonts", f"{s}/usr/X11R6/lib/X11/fonts/Type1"])
        self.xvfb = subprocess.Popen(
            ["Xvfb", f":{self.display}", "-screen", "0", f"{WIDTH}x{HEIGHT}x24", "-dpi", "100", "-ac", "-fp", fp],
            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        time.sleep(1.5)
        if self.xvfb.poll() is not None:
            sys.exit(f"Xvfb :{self.display} did not start; choose another --display")
        return self

    def xdo(self, *args: str) -> str:
        return subprocess.run(["xdotool", *args], env=dict(os.environ, DISPLAY=f":{self.display}"),
                              capture_output=True, text=True).stdout


def capture(wants: list[tuple[Path, int, int]], display: int, cli: Path, reveal: bool = False,
            name: str | None = None, tenths: int = 20) -> dict:
    """Takes the pictures that are not kept yet. `wants`: (file, zoom in percent, page)."""
    out = {w: key(w[0], w[1], w[2], reveal) for w in wants}
    todo = [w for w in wants if not out[w].is_file()]
    KEPT.mkdir(parents=True, exist_ok=True)
    if not todo:
        return out
    batch = Path(tempfile.mkdtemp(prefix="wp_window_"))
    try:
        for d in ("in", "out"):
            (batch / d).mkdir()
            (batch / d).chmod(0o777)
        files = sorted({w[0] for w in todo})
        todo.sort(key=lambda w: (files.index(w[0]), w[1], w[2]))
        src = ['Application (A1; "WordPerfect"; Default; "US")', "Display (On!)", "Wait (30)"]
        last = None
        for n, (f, zoom, page) in enumerate(todo, 1):
            if last is None or last[0] != f:
                if last is not None:
                    src.append("Close (No!)")
                i = files.index(f) + 1
                shutil.copyfile(f, batch / "in" / f"{i}.wp")
                src += [f'FileOpen ("/batch/in/{i}.wp")', "PosDocVeryTop ()"]
                if reveal and last is None:
                    src.append("RevealCodes (On!)")
            if last is None or last[:2] != (f, zoom):
                src += [f"DisplayZoom ({zoom})" if zoom != 100 or last is not None else "", "PosDocVeryTop ()"]
                at = 1
            src += ["PosPageNext ()"] * (page - at)
            at = page
            src.append(STEP.format(n=n, tenths=tenths))
            last = (f, zoom, page)
        src = [x for x in src if x] + ["Wait (40)"]  # the window changes when the macro ends
        (batch / "m.src").write_text("\n".join(src) + "\n")
        r = subprocess.run([str(cli), "encode-macro", "--src", str(batch / "m.src"), "--out", str(batch / "m.wcm")],
                           capture_output=True, text=True)
        if r.returncode:
            sys.exit(f"macro: {r.stderr[-400:]}")
        with Window(display, batch) as wp:
            wp.name = name or f"{os.environ.get('WORDEXACT_CONTAINER', 'wordexact')}_window_{os.getpid()}"
            wp.docker("cp /batch/m.wcm /work/m.wcm; exec setarch x86_64 -R /usr/lib/wp8/wpbin/xwp "
                      f"-display :{display} -macro /work/m.wcm", detach=True)
            wp.xdo("mousemove", str(WIDTH - 5), str(HEIGHT - 5))  # the shadow cursor stays out of the picture
            for n, w in enumerate(todo, 1):
                # The text cursor is in every picture, so there are two with the cursor in two places.
                shots = [batch / f"{k}.png" for k in "ab"]
                for s in shots:
                    mark, t = batch / "out" / f"{n}{s.stem}.wpd", time.monotonic()
                    while not (mark.exists() and mark.stat().st_size > 16):
                        if time.monotonic() - t > 60 or not wp.alive():
                            wp.shot(KEPT / "stall.png")
                            sys.exit(f"no progress at {w}; picture in {KEPT / 'stall.png'}")
                        time.sleep(0.05)
                    time.sleep(0.7)
                    wp.shot(s)
                subprocess.run(["convert", *map(str, shots), "-evaluate-sequence", "max", str(out[w])], check=True)
    finally:
        shutil.rmtree(batch, ignore_errors=True)
    return out


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("files", nargs="+", type=Path)
    ap.add_argument("--zoom", nargs="+", type=int, default=[100])
    ap.add_argument("--pages", type=int, default=1, help="the first N pages")
    ap.add_argument("--reveal", action="store_true", help="with the Reveal Codes pane open")
    ap.add_argument("--display", type=int, default=110)
    ap.add_argument("--wp-cli", type=Path, default=C.REPO_ROOT / "target/release/wp-cli")
    a = ap.parse_args()
    got = capture([(f.resolve(), z, p) for f in a.files for z in a.zoom for p in range(1, a.pages + 1)],
                  a.display, a.wp_cli, a.reveal)
    for (f, z, p), png in got.items():
        print(f"{f.name} {z} % page {p}: {png}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
