#!/usr/bin/env python3
"""Ask live WordPerfect 8.1 where every line of a document is.

A PerfectScript macro opens each file in one xwp session, walks down line by
line and writes, for every line, the page number, the vertical position, the
horizontal position at the end of the line and the one at its start (WP's
`?Page`, `?Line`, `?Position`; inches from the paper edge, turned into WPU
here). It then saves WP's own reflowed copy of the file. About 20 seconds a
document, no print path and no dialog.

The same lines are taken from `wp-cli layout`, and both are printed side by
side; rows that differ are marked `<<<`.

  python3 scripts/wp_line_probe.py --display 230 a.wpd b.wpd
  python3 scripts/wp_line_probe.py --display 230 --json out.json --keep-soft-ends a.wpd

Things to know when reading the result (docs/re/27-line-breaking.md, section 9):
- `?Line` is the top of the line, `?Position` the pen position.
- At the start of a line the cursor is in front of indent and tab codes, so the
  start of a first indented line reads as the margin.
- `?Line` does not include a top or bottom binding offset.
- Inside balanced columns the vertical position can be stale; use the codes of
  the saved copy (`doc` in the JSON output) there.
- The walk stops when a step down no longer moves the cursor, or after
  `--max-lines` lines.
- WP keeps stored soft line and page ends where it sees no reason to lay the
  text out again; by default they are removed before WP opens the file.

Needs the reference set-up of scripts/setup_reference.sh, Docker and Xvfb.
"""

from __future__ import annotations

import argparse
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import compare_real_files as C  # noqa: E402

MACRO = """Application (A1; "WordPerfect"; Default; "US")
For (i; 1; i <= %d; i + 1)
FileOpen ("/batch/in/" + NumStr(i; 0) + ".wp")
PosDocVeryTop ()
FileNew ()
SwitchDoc (1)
PosDocVeryTop ()
k := 0
s := 0
Repeat
PosLineEnd ()
p := ?Page
l := ?Line
x := ?Position
PosLineBeg ()
b := ?Position
PosLineEnd ()
SwitchDoc (2)
Type (NumStr(p; 0) + "," + NumStr(l; 5) + "," + NumStr(x; 5) + "," + NumStr(b; 5))
HardReturn ()
SwitchDoc (1)
PosLineDown ()
PosLineEnd ()
If ((?Page = p) And (?Line = l))
s := 1
EndIf
k := k + 1
Until ((s = 1) Or (k > %d))
FileSave ("/batch/out/" + NumStr(i; 0) + "_doc.wpd"; WordPerfect_60!; Yes!)
Close (No!)
FileSave ("/batch/out/" + NumStr(i; 0) + "_pos.wpd"; WordPerfect_60!; Yes!)
Close (No!)
EndFor
"""


def default_cli() -> Path:
    for kind in ("release", "debug"):
        p = C.REPO_ROOT / "target" / kind / "wp-cli"
        if p.exists():
            return p
    sys.exit("build wp-cli first (cargo build -p wp-cli)")


def run(files, display: int, cli: Path | None = None, max_lines: int = 400, stall: int = 40,
        strip: bool = True, name: str | None = None, batch: Path | None = None, macro: str = MACRO) -> dict:
    """Walk `files` in live WP. Returns {path: {"wp_lines": [(page, y, x_end, x_start)], "doc": saved copy}}."""
    cli = cli or default_cli()
    own = batch is None
    batch = Path(batch or tempfile.mkdtemp(prefix="wp_line_probe_")).resolve()
    for d in ("in", "out"):
        shutil.rmtree(batch / d, ignore_errors=True)
        (batch / d).mkdir(parents=True)
    os.chmod(batch, 0o755)
    os.chmod(batch / "out", 0o777)
    for i, f in enumerate(files, 1):
        data = Path(f).read_bytes()
        (batch / "in" / f"{i}.wp").write_bytes(C.without_soft_ends(data) if strip else data)
    (batch / "m.src").write_text(macro % (len(files), max_lines))
    subprocess.run([str(cli), "encode-macro", "--src", str(batch / "m.src"), "--out", str(batch / "m.wcm")],
                   check=True, capture_output=True)
    res = {}
    with C.Xwp(display, batch) as wp:
        wp.name = name or f"wp_line_probe_{os.getpid()}"
        wp.docker("cp /batch/m.wcm /work/m.wcm; exec setarch x86_64 -R /usr/lib/wp8/wpbin/xwp "
                  f"-display :{display} -macro /work/m.wcm", detach=True)
        t = time.monotonic()
        want = batch / "out" / f"{len(files)}_pos.wpd"
        while time.monotonic() - t < stall * len(files):
            if want.exists() and want.stat().st_size > 16:
                time.sleep(1)
                break
            if not wp.alive():
                print("xwp ended early", file=sys.stderr)
                break
            time.sleep(0.5)
        else:
            wp.shot(batch / "stall.png")
            print("no progress; screenshot in", batch / "stall.png", file=sys.stderr)
            own = False
        wp.stop()
    for i, f in enumerate(files, 1):
        pos, doc = batch / "out" / f"{i}_pos.wpd", batch / "out" / f"{i}_doc.wpd"
        rows = []
        if pos.exists():
            cur = ""
            for b, _sub, _f, _p, _nd in C.Wpd(pos.read_bytes()).main:
                if b < 0x80 and chr(b) in "0123456789,.-":
                    cur += chr(b)
                elif b == 0xCC:
                    if cur.count(",") == 3:
                        p, y, x, xb = cur.split(",")
                        rows.append((int(p), round(float(y) * 1200), round(float(x) * 1200), round(float(xb) * 1200)))
                    cur = ""
        res[str(f)] = {"wp_lines": rows, "doc_bytes": doc.read_bytes() if doc.exists() else None}
    if own:
        shutil.rmtree(batch, ignore_errors=True)
    return res


def ours(f, cli: Path | None = None):
    """Our lines of the same file: (page, y, x_end, x_start, text, ended_by)."""
    lay = json.loads(subprocess.run([str(cli or default_cli()), "layout", "--wpd", str(f)],
                                    capture_output=True, check=True).stdout)
    out = []
    for p in lay["pages"]:
        for ln in p["lines"]:
            out.append((p["page_index"] + 1, ln["y_top_wpu"], ln["x_start_wpu"] + ln["width_wpu"],
                        ln["x_start_wpu"], ln["text"], ln["ended_by"]))
    return lay, out


def report(files, **kw) -> dict:
    cli = kw.get("cli")
    r = run(files, **kw)
    for f in files:
        lay, o = ours(f, cli)
        wpl = r[str(f)]["wp_lines"]
        print("=====", f, "ours: pages", lay["page_count"], "lines", len(o), "| WP: lines", len(wpl),
              "pages", (max(x[0] for x in wpl) if wpl else None))
        for k in range(max(len(o), len(wpl))):
            a = o[k] if k < len(o) else None
            b = wpl[k] if k < len(wpl) else None
            same = (a and b and a[0] == b[0] and abs(a[1] - b[1]) <= 1 and abs(a[2] - b[2]) <= 2
                    and abs(a[3] - b[3]) <= 2)
            left = f"ours {a[:4]} {a[5][:4]} {a[4][:28]!r:32}" if a else "ours None"
            print(f"  {k:3d} {left} WP(page,y,x_end,x_start) {b}{'' if same else '  <<<'}")
        doc = r[str(f)]["doc_bytes"]
        if doc:
            wb, ob = C.Wpd(doc).soft_breaks(), C.our_soft_breaks(lay)
            print("  soft line ends: WP", sum(wb.values()), "ours", sum(ob.values()), "equal", sum((wb & ob).values()))
    return r


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("files", nargs="+", type=Path)
    ap.add_argument("--display", type=int, required=True, help="free X display number for Xvfb")
    ap.add_argument("--wp-cli", type=Path, default=None)
    ap.add_argument("--max-lines", type=int, default=400)
    ap.add_argument("--stall", type=int, default=40, help="seconds a file before giving up")
    ap.add_argument("--keep-soft-ends", action="store_true", help="give WP the file as it is")
    ap.add_argument("--name", default=None, help="name of the Docker container")
    ap.add_argument("--json", type=Path, default=None, help="write WP's and our lines here")
    ap.add_argument("--save-docs", type=Path, default=None, help="folder for WP's reflowed copies")
    a = ap.parse_args()
    r = report(a.files, display=a.display, cli=a.wp_cli, max_lines=a.max_lines, stall=a.stall,
               strip=not a.keep_soft_ends, name=a.name)
    if a.save_docs:
        a.save_docs.mkdir(parents=True, exist_ok=True)
        for f in a.files:
            if r[str(f)]["doc_bytes"]:
                (a.save_docs / (f.stem + ".wp_reflow.wpd")).write_bytes(r[str(f)]["doc_bytes"])
    if a.json:
        out = {}
        for f in a.files:
            _lay, o = ours(f, a.wp_cli)
            out[str(f)] = {"wp_lines": r[str(f)]["wp_lines"], "our_lines": o}
        a.json.write_text(json.dumps(out, indent=1))
    return 0


if __name__ == "__main__":
    sys.exit(main())
