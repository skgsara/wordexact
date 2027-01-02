#!/usr/bin/env python3
"""Pictures of WP 8.1's window, a whole page at a time, as the reference for the canvas.

One xwp runs on an Xvfb that is tall enough for a page. A PerfectScript macro opens
each file, goes to the pages asked for and waits; this script then takes a picture and
cuts out the document area. The pictures are kept, by the file's SHA-256, zoom and
page, in the gitignored `reference/canvas_work/seen/`. Nothing of it is committed: the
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

# "seen": documents of several pages after a visit to their end. Before that WP shows 1 as the number of pages.
KEPT = C.REPO_ROOT / "reference" / "canvas_work" / "seen"
WIDTH, HEIGHT = 1400, 1900
# The document area of a window at the upper left corner of the screen: first column and row, width
# and height. WP makes its window this large itself; it does not survive being made larger.
AREA = (6, 99, 850, 997)

# The color of the places where WP's cursor stood.
UNSEEN = "#ff00ff"

# After each place the macro waits until the picture is taken.
STOP = """FileSave ("/batch/out/{n}{k}.wpd"; WordPerfect_60!; Yes!)
Repeat
Wait (2)
FileExists (Taken; "/batch/out/{n}{k}.taken")
Until (Taken)"""
STEP = "\n".join([STOP.replace("{k}", "a"), "PosLineEnd ()", STOP.replace("{k}", "b"), "PosLineDown ()",
                  STOP.replace("{k}", "c"), "PosLineUp ()"])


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


def combine(shots: list[Path], out: Path) -> None:
    """One picture of several with the cursor in different places.

    The window can scroll between two of them: then only those are used that differ least, and where they differ
    the cursor stood, so that what is there is not known.
    """
    def differ(a: Path, b: Path) -> int:
        x, y, w, h = AREA
        r = subprocess.run(["compare", "-metric", "AE", *(f"{p}[{w}x{h}+{x}+{y}]" for p in (a, b)), "null:"],
                           capture_output=True, text=True)
        return int(float(r.stderr.split()[0]))

    near = {p: [q for q in shots if differ(p, q) < 5000] for p in shots}
    # If every place has another view, the page is empty and the first picture is used with its cursor.
    use = list(map(str, max(near.values(), key=len)))
    if len(use) == 3:
        # The cursor stands in another place in each, so two of the three show what is under it.
        subprocess.run(["convert", *use, "-evaluate-sequence", "median", str(out)], check=True)
        return
    subprocess.run(["convert", "(", *use, "-evaluate-sequence", "max", "-write", "mpr:most", ")",
                    "(", *use, "-evaluate-sequence", "min", "mpr:most", "-compose", "difference", "-composite",
                    "-colorspace", "Gray", "-threshold", "0", "-morphology", "Dilate", "Rectangle:1x5", "-write",
                    "mpr:cursor", "-fill", UNSEEN, "-opaque", "white", ")", "mpr:cursor", "-compose", "over",
                    "-composite", str(out)], check=True)


def not_zoomed(pic: Path) -> bool:
    """Whether WP had not zoomed yet: the picture is nearly the one of the same page at another zoom."""
    sha, _, rest = pic.name.split("_", 2)
    for other in KEPT.glob(f"{sha}_*_{rest}"):
        r = subprocess.run(["compare", "-metric", "AE", "-crop", "834x783+6+117", str(pic), str(other), "null:"],
                           capture_output=True, text=True)
        if other != pic and float(r.stderr.split()[0]) < 400:
            # A page that is white in both says nothing.
            dark = subprocess.run(["convert", str(pic), "-crop", "834x783+6+117", "-threshold", "40%", "-negate",
                                   "-format", "%[fx:mean*w*h]", "info:"], capture_output=True, text=True).stdout
            if float(dark) > 600:
                return True
    return False


def capture(wants: list[tuple[Path, int, int]], display: int, cli: Path, reveal: bool = False,
            name: str | None = None, tries: int = 3) -> dict:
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
                src += [f'FileOpen ("/batch/in/{i}.wp")', *(["PosDocBottom ()"] if any(w[0] == f and w[2] > 1 for w in wants) else []),
                        "PosDocVeryTop ()"]
                if reveal and last is None:
                    src.append("RevealCodes (On!)")
            if last is None or last[:2] != (f, zoom):
                # Without the wait, and now and then with it, the next pictures still show the old zoom.
                src += [f"DisplayZoom ({zoom})\nWait (10)\nDisplayZoom ({zoom})\nWait (5)" if zoom != 100 or last is not None else "", "PosDocVeryTop ()"]
                at = 1
            src += ["PosPageNext ()"] * (page - at)
            at = page
            src.append(STEP.format(n=n))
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
            late = []
            for n, w in enumerate(todo, 1):
                # The text cursor is in every picture, so there are three with the cursor in three places.
                shots = [batch / f"{k}.png" for k in "abc"]
                for s in shots:
                    mark, t = batch / "out" / f"{n}{s.stem}.wpd", time.monotonic()
                    while not (mark.exists() and mark.stat().st_size > 16):
                        if time.monotonic() - t > 60 or not wp.alive():
                            wp.shot(KEPT / "stall.png")
                            sys.exit(f"no progress at {w}; picture in {KEPT / 'stall.png'}")
                        time.sleep(0.05)
                    wp.xdo("mousemove", str(WIDTH - 5), str(HEIGHT - 5))
                    # A busy machine draws late: until two pictures are the same.
                    last = None
                    for _ in range(6):
                        time.sleep(0.4)
                        wp.shot(s)
                        now = subprocess.run(["convert", str(s), "rgb:-"], capture_output=True).stdout
                        if now == last:
                            break
                        last = now
                    mark.with_suffix(".taken").touch()
                combine(shots, out[w])
                if not_zoomed(out[w]):
                    out[w].unlink()
                    late.append(w)
    finally:
        shutil.rmtree(batch, ignore_errors=True)
    if late:
        if tries == 0:
            sys.exit(f"WP did not zoom for {late}")
        capture(late, display, cli, reveal, name, tries - 1)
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
