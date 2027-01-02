#!/usr/bin/env python3
"""Phase 13 gate: the document canvas against the window of live WP 8.1, exactly.

For the first pages of every fixture (and, with --zoom, at other zooms) four things are
compared, without tolerance:

  pages  the number of pages of the whole document: wordexact's against WP's own print
  lines  text lines whose letters are the same and end at the same place as in WP's print
  rows   text lines of the page that stand in WP's pixel rows: of the shifts -3 to 3, the
         line coincides best with WP's picture at shift 0
  ink    dark pixels of WP's picture that are dark here too, and dark pixels only here
  other  pixels of any other color than in WP's picture

The places where WP's cursor stood while the pictures were taken are not compared, a few columns one pixel
wide and as high as a line, nor the gaps and dots it left in the guide lines at the margins.
The last pixel row of the area is the frame of WP's window and its second scroll bar lies over the rows
below a page that is wider than the window: they are not compared. Nor is a page on whose place WP's picture
shows nothing at all, as `phase9_m2_longdoc` page 3, where WP's window does not follow its cursor.

The floors in `tests/data/canvas_floors.json` hold for each fixture what was reached. The
gate fails when a figure is below its floor; `--raise` writes better figures into the
file and never a worse one. A figure below 100 % is printed as NOT EXACT: passing this
gate means "no worse than recorded", not "the same as WP".

  python3 scripts/gate_phase13_canvas.py            # build as users get it
  python3 scripts/gate_phase13_canvas.py --raise
  python3 scripts/gate_phase13_canvas.py --real     # 16 real files of reference/ in place of the fixtures
  python3 scripts/gate_phase13_canvas.py --zoom 75 150 --only phase2 --diff /tmp/d

WP's pictures are taken once (wp_window.py, about 2 s a page) and kept in the gitignored
`reference/canvas_work/seen/`. Needs Docker, Xvfb and ImageMagick for the first run only.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import compare_print as CP  # noqa: E402
import wp_window as W  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent
FLOORS = ROOT / "tests" / "data" / "canvas_floors.json"
MAX_PAGES = 3
# Real files with fonts of printers, which the fixtures do not have: 10 of WP 6-8 and 6 shipped ones.
REAL = ("336216fd04e5", "43d5eb629559", "0efea9fd4d5f", "7076783455b3", "8d6cbe252cc4", "1a03c8ba7ca2", "97a76ace5645",
        "8ee3dd3b2b29", "f3e76282921f", "448901", "resume.wpt", "lawfax.wpt", "report", "report1.wpt", "report3.wpt", "memo1.wpt")
LINES_FROM = ("pages", "lines", "rows", "ink")


def ink_rows(png: Path, area: tuple[int, int, int, int]) -> list[int]:
    """Dark pixels of a part of a picture: one integer a row, bit 0 the leftmost column."""
    x, y, w, h = area
    raw = subprocess.run(["convert", str(png), "-crop", f"{w}x{h}+{x}+{y}", "+repage", "-colorspace", "Gray",
                          "-depth", "8", "gray:-"], capture_output=True, check=True).stdout
    assert len(raw) == w * h, (png, len(raw), w, h)
    table = bytes(0x31 if v < 128 else 0x30 for v in range(256))
    bits = raw.translate(table)[::-1]  # the last pixel becomes the highest bit
    n = len(bits)
    return [int(bits[n - (r + 1) * w:n - r * w], 2) for r in range(h)]


def unseen(png: Path) -> list[int]:
    """The places where WP's cursor stood, as `ink_rows` gives the dark pixels: those marked by `wp_window`,
    and what the cursor left in an upright guide line, a gap as high as a line or a part of the cursor."""
    x, y, w, h = W.AREA
    rgb = subprocess.run(["convert", str(png), "-crop", f"{w}x{h}+{x}+{y}", "+repage", "-depth", "8", "rgb:-"],
                         capture_output=True, check=True).stdout
    red, green, blue = rgb[0::3], rgb[1::3], rgb[2::3]
    hidden = [0] * h
    for at in re.finditer(rb"\x00+", green):  # the mark has no green
        for i in range(*at.span()):
            if red[i] == blue[i] == 255:
                hidden[i // w] |= 1 << i % w
    for c in range(1, w - 1):
        column = green[c::w]
        if column.count(204) < 300:
            continue
        for gap in re.finditer(rb"(?<=\xcc)(?:\xff{1,40}|\x00{1,40})(?=\xcc)", column):
            run = range(*gap.span())
            if column[run[0]] or all(green[r * w + c - 1] == green[r * w + c + 1] == 255 for r in run):
                for r in run:
                    hidden[r] |= 1 << c
    return hidden


def count(rows: list[int]) -> int:
    return sum(r.bit_count() for r in rows)


def common(a: list[int], b: list[int], shift: int = 0) -> int:
    """Ink of `a` that is also in `b` moved down by `shift` rows."""
    return sum((r & b[i - shift]).bit_count() for i, r in enumerate(a) if r and 0 <= i - shift < len(b))


def side_scroll(wp: list[int], us: list[int]) -> int:
    """How many columns WP's window is scrolled to the right."""
    return max(range(0, 900), key=lambda s: (common(wp, [r >> s for r in us]), -s))


def page_shift(wp: list[int], us: list[int]) -> int:
    """How far WP's window is scrolled: the shift at which the pictures agree best."""
    best = max(range(-1100, 1101), key=lambda s: (common(wp[::1], us, s), -abs(s)))
    return best if common(wp, us, best) else 0


def other_colors(wp: Path, us: Path, left: int, shift: int, size: tuple[int, int]) -> int:
    """Pixels of another color in the part both pictures have, ours moved by `left` and `shift`."""
    w, h = size
    x, y = W.AREA[:2]
    high = h - abs(shift)
    a = f"{wp}[{w}x{high}+{x}+{y + max(0, shift)}]"
    b = f"{us}[{w}x{high}+{left}+{max(0, -shift)}]"
    r = subprocess.run(["compare", "-metric", "AE", a, b, "null:"], capture_output=True, text=True)
    return int(float(r.stderr.split()[0]))


def render(cli: Path, wpd: Path, zoom: int, page: int, env: dict, tmp: Path, size: tuple[int, int]) -> Path:
    out = tmp / f"{wpd.stem}_{zoom}_{page}.png"
    r = subprocess.run([str(cli), "render", "--wpd", str(wpd), "--out", str(out), "--width", str(size[0]),
                        "--height", str(size[1]), "--zoom", str(zoom), "--page-origin-x", "0", "--page-origin-y", "0",
                        "--page", str(page)], env=env, cwd=tmp, capture_output=True, text=True)
    if r.returncode:
        sys.exit(f"render {wpd.name}: {r.stderr[-300:]}")
    return out


# Files with codes of old wordexact versions. WP shows nothing of these, so its pictures are taken of
# what wordexact makes of the file when it saves it.
PRIVATE = {"phase9_m3_old_boxes.wpd", "legacy_reference_codes.wpd"}


def measure(wpd: Path, zoom: int, pages: int, pics: dict, cli: Path, env: dict, tmp: Path, diff: Path | None) -> dict:
    layout = json.loads(subprocess.run([str(cli), "layout", "--wpd", str(wpd)], env=env, cwd=tmp, capture_output=True,
                                       text=True, check=True).stdout)
    got = {"ink": 0, "wp_ink": 0, "our_ink": 0, "other": 0, "rows": 0, "row_lines": 0, "pages": len(layout["pages"])}
    bad = []
    q = (2400 + zoom) // (2 * zoom)  # WPU to a pixel (docs/re/29, 6.1)
    w, h = W.AREA[2], W.AREA[3]
    wide = w if zoom <= 100 else w + 900
    scroll = 0
    # Rows that are compared: without the frame, and without the second scroll bar.
    is_wide = any(p["page_width_wpu"] // q > w or "binding_wpu" in p for p in layout["pages"])
    rows = h - 25 if is_wide else h - 1
    for page in range(1, pages + 1):
        wp = ink_rows(pics[wpd, zoom, page], W.AREA)[:rows]
        cursor = unseen(pics[wpd, zoom, page])[:rows]
        wp = [r & ~c for r, c in zip(wp, cursor)]
        is_shown = count(wp) > 0
        drawn = render(cli, wpd, zoom, page, env, tmp, (wide, h))
        us = ink_rows(drawn, (0, 0, wide, h))[:rows]
        if zoom > 100:
            scroll = side_scroll(wp, us)
            us = [(r >> scroll) & ((1 << w) - 1) for r in us]
        elif zoom < 100 and page <= len(layout["pages"]):
            # Beside and below the paper there is more than paper.
            paper = layout["pages"][page - 1]
            right, below = paper["page_width_wpu"] // q - 1, paper["page_height_wpu"] // q - 1
            wp, us = ([r & ((1 << right) - 1) if y < below or page > 1 else 0 for y, r in enumerate(x)] for x in (wp, us))
        shift = 0 if page == 1 else page_shift(wp, us)
        if zoom < 100 and page > 1 and page <= len(layout["pages"]):
            # WP shows the end of the page before and the beginning of the next one.
            high = layout["pages"][page - 1]["page_height_wpu"] // q - 1
            wp = [r if shift <= i < shift + high else 0 for i, r in enumerate(wp)]
            us = [r if i < high else 0 for i, r in enumerate(us)]
        us = [r & ~cursor[i + shift] if 0 <= i + shift < rows else r for i, r in enumerate(us)]
        both = common(wp, us, shift)
        if zoom >= 100 and is_shown:
            # No color of ours is that of the cursor's places.
            hidden = count([c for i, c in enumerate(cursor) if 0 <= i - shift < rows])
            got["other"] += other_colors(pics[wpd, zoom, page], drawn, scroll, shift, (w, rows)) - hidden
        got["ink"] += both
        got["wp_ink"] += count(wp)
        seen = [r for i, r in enumerate(us) if 0 <= i + shift < len(wp)]
        got["our_ink"] += count(seen) if is_shown else 0
        for ln in layout["pages"][page - 1]["lines"] if page <= len(layout["pages"]) else []:
            if not ln["text"].strip():
                continue
            top, bottom = ln["y_top_wpu"] // q, (ln["y_top_wpu"] + ln["line_height_wpu"]) // q + 1
            if top + shift < 3 or bottom + shift > len(wp) - 3:
                continue
            part = us[top:bottom]
            # Only as wide as the line: another column may stand beside it.
            x0 = min(w, max(0, ln["x_start_wpu"] // q - 2 - scroll))
            x1 = max(x0, min(w, (ln["x_start_wpu"] + ln["width_wpu"]) // q + 3 - scroll))
            mask = ((1 << x1) - 1) ^ ((1 << x0) - 1)
            part = [r & mask for r in part]
            if not count(part):
                continue
            fit = {s: sum((r & wp[top + i + shift + s]).bit_count() for i, r in enumerate(part)) for s in range(-3, 4)}
            best = max(fit, key=lambda s: (fit[s], -abs(s)))
            got["row_lines"] += 1
            got["rows"] += best == 0
            if best:
                bad.append(f"page {page}: {ln['text'][:40]!r} stands {best:+d} rows from here in WP")
        if diff:
            overlay(wp, us, shift, diff / f"{wpd.stem}_{zoom}_{page}.ppm")
    got["bad_rows"] = bad
    return got


def overlay(wp: list[int], us: list[int], shift: int, out: Path) -> None:
    """Black: both, red: WP only, blue: wordexact only."""
    w, h = W.AREA[2], W.AREA[3]
    data = bytearray(b"\xff" * (3 * w * h))
    for y, r in enumerate(wp):
        o = us[y - shift] if 0 <= y - shift < len(us) else 0
        for bits, rgb in ((r & o, b"\0\0\0"), (r & ~o, b"\xff\0\0"), (o & ~r, b"\x30\x60\xff")):
            while bits:
                x = (bits & -bits).bit_length() - 1
                data[3 * (y * w + x):3 * (y * w + x) + 3] = rgb
                bits &= bits - 1
    out.write_bytes(b"P6 %d %d 255\n" % (w, h) + data)
    subprocess.run(["convert", str(out), str(out.with_suffix(".png"))], check=True)
    out.unlink()


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--wp-cli", type=Path, default=ROOT / "target/release/wp-cli")
    ap.add_argument("--zoom", nargs="+", type=int, default=[100])
    ap.add_argument("--only", help="fixtures whose name contains this")
    ap.add_argument("--corel-fonts", action="store_true", help="with Corel's fonts of reference/, not as users get it")
    ap.add_argument("--raise", dest="lift", action="store_true", help="write figures that are better into the floors")
    ap.add_argument("--diff", type=Path, help="directory for pictures of the differences")
    ap.add_argument("--display", type=int, default=110)
    ap.add_argument("--verbose", action="store_true")
    ap.add_argument("--real", action="store_true", help="the real files listed in REAL")
    ap.add_argument("--files", nargs="+", type=Path, help="these documents in place of the fixtures; floors by file name")
    return gate(ap.parse_args())


def check_files(files: list[Path], cli: Path, display: int = 110) -> bool:
    """For the phase scripts: no figure of `files` is below its floor."""
    a = argparse.Namespace(wp_cli=cli, zoom=[100], only=None, corel_fonts=False, lift=False, diff=None, real=False,
                           display=display, verbose=False, files=files)
    return gate(a) == 0


def converted(f: dict, cli: Path) -> dict:
    """The file as wordexact saves it, in WP's own codes."""
    out = CP.CACHE.parent / "converted" / f["name"]
    out.parent.mkdir(parents=True, exist_ok=True)
    script = [{"cmd": "open_wpd", "path": str(f["path"])}, {"cmd": "save_wpd", "path": str(out)}]
    r = subprocess.run([str(cli), "json"], input="\n".join(map(json.dumps, script)), capture_output=True, text=True)
    if r.returncode or '"ok":false' in r.stdout:
        sys.exit(f"{f['name']}: {r.stdout[-300:]}{r.stderr[-300:]}")
    return f | {"path": out, "sha": hashlib.sha256(out.read_bytes()).hexdigest()}


def gate(a: argparse.Namespace) -> int:
    cli = a.wp_cli.resolve()
    env = dict(os.environ)
    if a.files:
        docs = [{"set": "files", "name": p.name, "path": p.resolve(), "sha": hashlib.sha256(p.read_bytes()).hexdigest()}
                for p in a.files]
    elif a.real:
        docs = [f for f in CP.collect(["native", "shipped"])
                if f["name"] in REAL or f["set"] == "native" and any(part in REAL for part in re.split("[_.]", f["name"]))]
    else:
        docs = [f for f in CP.collect(["fixtures"]) if not a.only or a.only in f["name"]]
    docs = [converted(f, cli) if f["name"] in PRIVATE else f for f in docs]
    CP.print_missing(docs, f"{os.environ.get('WORDEXACT_CONTAINER', 'wordexact')}_gate_{os.getpid()}", (0, 1))
    files = [f["path"] for f in docs]
    printed = {f["path"]: CP.read_wp(CP.cached(f)) for f in docs}
    todo = [(f, z, p) for f in files for z in a.zoom for p in range(1, min(MAX_PAGES, len(printed[f])) + 1)]
    pics = W.capture(todo, a.display, cli)
    floors = json.loads(FLOORS.read_text()) if FLOORS.is_file() else {}
    if a.diff:
        a.diff.mkdir(parents=True, exist_ok=True)
        a.diff = a.diff.resolve()
    failed, exact, without = [], 0, 0
    print(f"{'':36}{'pages':>9}{'lines':>10}{'rows':>10}{'ink of WP':>16}{'':>8}{'only here':>11}{'other':>9}")
    total = {"ink": 0, "wp_ink": 0, "rows": 0, "row_lines": 0, "extra": 0}
    with tempfile.TemporaryDirectory() as t:
        tmp = Path(t)
        if a.corel_fonts:
            (tmp / "reference").symlink_to(ROOT / "reference")
        else:
            env["WORDEXACT_METRICS"] = "/nonexistent"

        def job(x):
            f, z = x
            g = measure(f, z, min(MAX_PAGES, len(printed[f])), pics, cli, env, tmp, a.diff)
            r = subprocess.run([str(cli), "export-ps", "--wpd", str(f), "--out", str(tmp / f"{f.stem}{z}.ps")], env=env, cwd=tmp, capture_output=True, text=True)
            if r.returncode:
                sys.exit(r.stderr)
            n, _ = CP.compare_pages(printed[f], CP.read_ours(tmp / f"{f.stem}{z}.ps"))
            return g | {"lines": n["text"], "wp_lines": n["lines"], "wp_pages": n["wp_pages"]}

        with ThreadPoolExecutor(2) as pool:
            work = [(f, z) for f in files for z in a.zoom]
            for (f, z), g in zip(work, pool.map(job, work)):
                name = f.stem + ("" if z == 100 else f" {z} %") + (" corel" if a.corel_fonts else "")
                share = 100 * g["ink"] / max(1, g["wp_ink"])
                extra = g["our_ink"] - g["ink"]
                now = {"pages": int(g["pages"] == g["wp_pages"]), "lines": g["lines"], "rows": g["rows"], "ink": g["ink"],
                       "extra": extra, "other": g["other"]}
                full = (now["pages"] and g["lines"] == g["wp_lines"] and g["rows"] == g["row_lines"]
                        and g["ink"] == g["wp_ink"] and not extra and not g["other"])
                exact += full
                floor = floors.get(name, {})
                without += name not in floors
                low = [k for k in LINES_FROM if now[k] < floor.get(k, 0)]
                low += [k for k in ("extra", "other") if now[k] > floor.get(k, 1 << 40)]
                failed += [f"{name}: {k} {now[k]}, floor {floor[k]}" for k in low]
                print(f"{name[:35]:36}{g['pages']:>5}/{g['wp_pages']:<3}{g['lines']:>6}/{g['wp_lines']:<3}"
                      f"{g['rows']:>6}/{g['row_lines']:<3}{g['ink']:>8}/{g['wp_ink']:<7}{share:>7.2f}%{extra:>11}{g['other']:>9}"
                      f"  {'EXACT' if full else 'NOT EXACT'}{'  BELOW FLOOR: ' + ', '.join(low) if low else ''}")
                if a.verbose:
                    print("\n".join("    " + b for b in g["bad_rows"]))
                for k in ("ink", "wp_ink", "rows", "row_lines"):
                    total[k] += g[k]
                total["extra"] += extra
                if a.lift:
                    best = {k: max(now[k], floor.get(k, 0)) for k in LINES_FROM}
                    best |= {k: min(now[k], floor.get(k, now[k])) for k in ("extra", "other")}
                    floors[name] = best
    print(f"\n{total['ink']} of WP's {total['wp_ink']} dark pixels ({100 * total['ink'] / max(1, total['wp_ink']):.2f} %) "
          f"are dark here too, {total['extra']} only here; {total['rows']} of {total['row_lines']} text lines stand in "
          f"WP's rows; {exact} of {len(files) * len(a.zoom)} exact")
    if a.lift:
        FLOORS.parent.mkdir(parents=True, exist_ok=True)
        FLOORS.write_text(json.dumps(floors, indent=1, sort_keys=True) + "\n")
        print(f"floors written to {FLOORS}")
    for f in failed:
        print("FAIL", f)
    if without and not a.lift:
        print(f"{without} of {len(files) * len(a.zoom)} have no recorded floor: their figures are shown, not judged")
    print("gate: " + ("FAILED" if failed else "no figure below its floor"))
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
