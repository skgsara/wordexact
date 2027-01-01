#!/usr/bin/env python3
"""Phase 2 visual & line-wrap differential harness: live WP 8.1 (Xvfb) vs wp-cli.

Pure Python 3 stdlib + ImageMagick (convert/compare). Zero pip dependencies.
All captured screenshots, WP 8.1-saved .wpd files, rendered PNGs, and diff
heatmaps are written strictly under gitignored reference/phase2_diff/<name>/.
"""

from __future__ import annotations

import argparse
import json
import os
import shutil
import signal
import struct
import subprocess
import sys
import time
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
SYSROOT = REPO_ROOT / "reference" / "sysroot"
DIFF_ROOT = REPO_ROOT / "reference" / "phase2_diff"
WP_CLI = REPO_ROOT / "target" / "debug" / "wp-cli"

# Measured live WP 8.1 (xwp) Page View window crop at 1024x768 (100 DPI):
# Paper inner white top-left = (6, 99), bottom above status bar = y 667 (height 568),
# width 850 (8.50" US Letter at 100 DPI).
CROP_X = 6
CROP_Y = 99
CROP_W = 850
CROP_H = 568


def read_ppm(path: Path) -> tuple[int, int, bytes]:
    dims = subprocess.check_output(
        ["identify", "-format", "%w %h", str(path)], text=True
    ).strip().split()
    w, h = int(dims[0]), int(dims[1])
    raw = subprocess.check_output(["convert", str(path), "-colorspace", "sRGB", "-depth", "8", "rgb:-"])
    assert len(raw) == w * h * 3, f"Expected {w*h*3} RGB bytes, got {len(raw)}"
    return w, h, raw


def run_wp81_capture(wpd_path: Path, out_dir: Path, display_num: int, wait_secs: float) -> None:
    if not (SYSROOT / "usr/lib/wp8/wpbin/xwp").is_file():
        raise SystemExit("reference/sysroot missing; run ./scripts/run_wp81_xvfb.sh --setup-only first.")

    out_dir.mkdir(parents=True, exist_ok=True)
    doc_abs = wpd_path.resolve()
    doc_name = doc_abs.name
    container = f"wordexact_diff_{os.getpid()}"
    fp = (
        "/usr/share/fonts/X11/misc,/usr/share/fonts/X11/75dpi,/usr/share/fonts/X11/100dpi,"
        f"/usr/share/fonts/X11/Type1,{SYSROOT}/usr/lib/wp8/shlib10/fonts,"
        f"{SYSROOT}/usr/X11R6/lib/X11/fonts/Type1"
    )
    xvfb_log = open(out_dir / "xvfb.log", "w")
    xvfb = subprocess.Popen(
        ["Xvfb", f":{display_num}", "-screen", "0", "1024x768x24", "-ac", "-fp", fp],
        stdout=xvfb_log,
        stderr=subprocess.STDOUT,
    )
    env = dict(os.environ, DISPLAY=f":{display_num}")
    try:
        time.sleep(1.0)
        subprocess.run(
            [
                "docker", "run", "-d", "--rm", "--name", container,
                "--user", f"{os.getuid()}:{os.getgid()}",
                "-v", "/tmp/.X11-unix:/tmp/.X11-unix",
                "-v", f"{SYSROOT}/lib/ld-linux.so.1.9.11:/lib/ld-linux.so.1:ro",
                "-v", f"{SYSROOT}/usr/lib/wp8:/usr/lib/wp8",
                "-v", f"{SYSROOT}/usr/lib/libc5-compat:/usr/lib/libc5-compat:ro",
                "-v", f"{SYSROOT}/usr/X11R6:/usr/X11R6:ro",
                "-v", f"{out_dir.resolve()}:/out",
                "-v", f"{doc_abs}:/in/{doc_name}:ro",
                "--tmpfs", "/work:rw,mode=1777",
                "--tmpfs", "/home/wp:rw,mode=1777",
                "-e", f"DISPLAY=:{display_num}",
                "-e", "HOME=/home/wp",
                "-e", "LANG=C",
                "-e", "LC_ALL=C",
                "-e", "PATH=/usr/lib/wp8/wpbin:/usr/lib/wp8/shbin10:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin",
                "-e", "LD_LIBRARY_PATH=/usr/lib/wp8/wpbin:/usr/lib/wp8/shlib10:/usr/lib/libc5-compat:/lib:/usr/lib",
                "-w", "/work",
                "debian:bookworm-slim",
                "sh", "-c",
                'cp "$1" "/work/$2" && chmod u+w "/work/$2" && exec /usr/lib/wp8/wpbin/xwp -display "$3" "/work/$2"',
                "_", f"/in/{doc_name}", doc_name, f":{display_num}",
            ],
            check=True,
            stdout=subprocess.DEVNULL,
        )
        time.sleep(wait_secs)

        # Page View screenshot BEFORE clicking (avoids WP 8.1 Shadow Cursor inserting spaces/indents).
        subprocess.run(["import", "-window", "root", str(out_dir / "wp81_page_full.png")], env=env, check=True)

        # Click top-left text origin (just inside left/top margin) to focus without shadow-cursor shift,
        # press Ctrl+Home, dirty minimally (space + BackSpace), and Ctrl+S to capture WP 8.1's [SRt] breaks.
        subprocess.run(["xdotool", "mousemove", "108", "205", "click", "1"], env=env, check=True)
        time.sleep(0.3)
        subprocess.run(["xdotool", "key", "ctrl+Home"], env=env, check=True)
        time.sleep(0.2)
        subprocess.run(["xdotool", "key", "space", "BackSpace"], env=env, check=True)
        time.sleep(0.3)
        subprocess.run(["xdotool", "key", "ctrl+s"], env=env, check=True)
        time.sleep(1.5)
        subprocess.run(["docker", "exec", container, "sh", "-c", f"cp '/work/{doc_name}' '/out/wp81_saved.wpd'"], check=True)

        # Toggle Reveal Codes (Alt+F3) and capture split view.
        subprocess.run(["xdotool", "key", "alt+F3"], env=env, check=True)
        time.sleep(1.0)
        subprocess.run(["import", "-window", "root", str(out_dir / "wp81_reveal_full.png")], env=env, check=True)
    finally:
        subprocess.run(["docker", "rm", "-f", container], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        xvfb.send_signal(signal.SIGTERM)
        try:
            xvfb.wait(timeout=3)
        except subprocess.TimeoutExpired:
            xvfb.kill()
        xvfb_log.close()

    # Crop exact document canvas region (both Page View and Reveal Codes split view).
    crop_spec = f"{CROP_W}x{CROP_H}+{CROP_X}+{CROP_Y}"
    subprocess.run(["convert", str(out_dir / "wp81_page_full.png"), "-crop", crop_spec, "+repage", str(out_dir / "wp81_page_crop.png")], check=True)
    subprocess.run(["convert", str(out_dir / "wp81_reveal_full.png"), "-crop", crop_spec, "+repage", str(out_dir / "wp81_reveal_crop.png")], check=True)


def extract_wp81_lines(wpd_path: Path) -> list[str]:
    """Decode visual lines from a WP 8.1-saved .wpd, splitting on HRt/SRt/ISRt/D0 EOL."""
    intl = "åÅæÆäÄáÁàÀâÂãÃçÇëËéÉèÈêÊíñÑøØõÕöÖüÜúùß"
    # Use exact WP_INTL_SHORTHANDS table from wp-core/src/codes.rs
    shorthands = [
        "å", "Å", "æ", "Æ", "ä", "Ä", "á", "à", "â", "ã", "Ã", "ç", "Ç", "ë", "é", "É",
        "è", "ê", "í", "ñ", "Ñ", "ø", "Ø", "õ", "Õ", "ö", "Ö", "ü", "Ü", "ú", "ù", "ß",
    ]
    _ = intl
    ext_map = {
        (4, 0): "•", (4, 5): "¶", (4, 6): "§", (4, 22): "®", (4, 23): "©",
        (4, 27): "‘", (4, 28): "’", (4, 29): "“", (4, 30): "”", (4, 33): "–",
        (4, 34): "—", (4, 41): "™", (4, 56): "…", (4, 72): "€",
    }
    fixed_lens = {
        0xF0: 4, 0xF1: 5, 0xF2: 3, 0xF3: 3, 0xF4: 3, 0xF5: 3,
        0xF6: 4, 0xF7: 4, 0xF8: 4, 0xF9: 5, 0xFA: 5, 0xFB: 6,
        0xFC: 6, 0xFD: 8, 0xFE: 8,
    }
    b = wpd_path.read_bytes()
    doc_ptr = struct.unpack_from("<I", b, 4)[0]
    fsize = struct.unpack_from("<I", b, 20)[0]
    da = b[doc_ptr:fsize]

    lines: list[str] = []
    cur: list[str] = []
    in_deleted = 0
    small_caps = False
    i = 0
    while i < len(da):
        c = da[i]
        if c == 0xF1:
            # 0xF1 02 01 00 0xF1 begins a deleted undo span; 0xF1 03 01 00 0xF1 ends it.
            sub_fn, sub_kind = da[i + 1], da[i + 2]
            if sub_fn == 0x02 and sub_kind == 0x01:
                in_deleted += 1
            elif sub_fn == 0x03 and sub_kind == 0x01 and in_deleted > 0:
                in_deleted -= 1
            i += 5
            continue
        if c == 0xF2 and da[i + 1] == 15:
            if in_deleted == 0:
                small_caps = True
            i += 3
            continue
        if c == 0xF3 and da[i + 1] == 15:
            if in_deleted == 0:
                small_caps = False
            i += 3
            continue
        if in_deleted > 0:
            if 0xD0 <= c <= 0xEF:
                i += struct.unpack_from("<H", da, i + 2)[0]
            elif c in fixed_lens:
                i += fixed_lens[c]
            else:
                i += 1
            continue
        if 0x01 <= c <= 0x20:
            ch = shorthands[c - 1]
            cur.append(ch.upper() if small_caps and ch.islower() else ch)
            i += 1
        elif 0x21 <= c <= 0x7F:
            ch = chr(c)
            cur.append(ch.upper() if small_caps and ch.islower() else ch)
            i += 1
        elif c in (0x80, 0x81):
            cur.append(" ")
            i += 1
        elif c == 0x84:
            cur.append("-")
            i += 1
        elif c in (0xBC, 0xCC, 0xCF, 0xC7):
            lines.append("".join(cur))
            cur = []
            i += 1
        elif 0xD0 <= c <= 0xEF:
            sub = da[i + 1]
            sz = struct.unpack_from("<H", da, i + 2)[0]
            if c == 0xD0 and sub in (1, 2, 3, 4, 5, 6, 9, 0x14, 0x15, 0x16, 0x17, 0x18, 0x19, 0x1C):
                lines.append("".join(cur))
                cur = []
            i += sz
        elif c == 0xF0:
            ch_num, ch_set = da[i + 1], da[i + 2]
            cur.append(ext_map.get((ch_set, ch_num), f"[{ch_set},{ch_num}]"))
            i += 4
        elif c in fixed_lens:
            i += fixed_lens[c]
        else:
            i += 1
    if cur or not lines:
        lines.append("".join(cur))
    while lines and lines[-1] == "":
        lines.pop()
    return lines


def detect_ink_bands(w: int, h: int, rgb: bytes, x_lo: int, x_hi: int, y_lo: int, y_hi: int) -> list[dict]:
    """Extract horizontal black-ink bands (R,G,B < 64) ignoring red spellcheck squiggles and gray guides."""
    def is_ink(x: int, y: int) -> bool:
        o = (y * w + x) * 3
        return rgb[o] < 64 and rgb[o + 1] < 64 and rgb[o + 2] < 64

    bands: list[dict] = []
    in_band = False
    y0 = 0
    for y in range(y_lo, y_hi):
        row_cnt = sum(1 for x in range(x_lo, x_hi) if is_ink(x, y))
        if row_cnt > 0 and not in_band:
            in_band = True
            y0 = y
        elif row_cnt == 0 and in_band:
            in_band = False
            ys = list(range(y0, y))
            xs = [x for x in range(x_lo, x_hi) if any(is_ink(x, yy) for yy in ys)]
            total = 0
            wy = 0
            best_row = y0
            best_cnt = -1
            for yy in ys:
                c = sum(1 for x in range(x_lo, x_hi) if is_ink(x, yy))
                total += c
                wy += yy * c
                if c > best_cnt:
                    best_cnt = c
                    best_row = yy
            if total >= 4 and (y - y0) >= 4:
                bands.append({
                    "y_top": y0,
                    "y_bot": y - 1,
                    "h": y - y0,
                    "centroid_y": wy / total,
                    "x_left": min(xs),
                    "x_right": max(xs),
                    "ink_px": total,
                    "peak_y": best_row,
                })
    return bands


def black_ink_metrics(ref_w: int, ref_h: int, ref_rgb: bytes, got_rgb: bytes) -> dict:
    def mask_set(rgb: bytes) -> set[tuple[int, int]]:
        out: set[tuple[int, int]] = set()
        for y in range(ref_h):
            row_off = y * ref_w * 3
            for x in range(ref_w):
                o = row_off + x * 3
                if rgb[o] < 64 and rgb[o + 1] < 64 and rgb[o + 2] < 64:
                    out.add((x, y))
        return out

    ref_m = mask_set(ref_rgb)
    got_m = mask_set(got_rgb)
    exact_inter = len(ref_m & got_m)
    exact_union = len(ref_m | got_m)

    # Dilate by 1 px (tolerates 1 px hinting stem phase difference).
    def near(pt: tuple[int, int], s: set[tuple[int, int]]) -> bool:
        x, y = pt
        for dy in (-1, 0, 1):
            for dx in (-1, 0, 1):
                if (x + dx, y + dy) in s:
                    return True
        return False

    ref_hit = sum(1 for p in ref_m if near(p, got_m))
    got_hit = sum(1 for p in got_m if near(p, ref_m))
    prec = got_hit / len(got_m) if got_m else 1.0
    rec = ref_hit / len(ref_m) if ref_m else 1.0
    f1_1px = (2 * prec * rec / (prec + rec)) if (prec + rec) > 0 else 0.0
    return {
        "ref_ink_px": len(ref_m),
        "got_ink_px": len(got_m),
        "exact_iou": round(exact_inter / exact_union, 4) if exact_union else 1.0,
        "precision_1px": round(prec, 4),
        "recall_1px": round(rec, 4),
        "f1_1px": round(f1_1px, 4),
    }


def make_overlay(ref_w: int, ref_h: int, ref_rgb: bytes, got_rgb: bytes, out_path: Path) -> None:
    """Write overlay PNG: match=black, WP8.1-only=red, wordexact-only=cyan, bg=white."""
    buf = bytearray(ref_w * ref_h * 3)
    for i in range(0, len(ref_rgb), 3):
        r_ink = ref_rgb[i] < 64 and ref_rgb[i + 1] < 64 and ref_rgb[i + 2] < 64
        g_ink = got_rgb[i] < 64 and got_rgb[i + 1] < 64 and got_rgb[i + 2] < 64
        if r_ink and g_ink:
            buf[i : i + 3] = b"\x00\x00\x00"
        elif r_ink:
            buf[i : i + 3] = b"\xe0\x20\x20"
        elif g_ink:
            buf[i : i + 3] = b"\x00\x99\xcc"
        else:
            buf[i : i + 3] = b"\xff\xff\xff"
    ppm_bytes = f"P6\n{ref_w} {ref_h}\n255\n".encode("ascii") + bytes(buf)
    subprocess.run(["convert", "ppm:-", str(out_path)], input=ppm_bytes, check=True)


def imagemagick_metric(ref_png: Path, got_png: Path, metric: str) -> str:
    res = subprocess.run(
        ["compare", "-metric", metric, str(ref_png), str(got_png), "null:"],
        capture_output=True,
        text=True,
    )
    return (res.stderr or res.stdout).strip()


def run_fixture(wpd_path: Path, display_num: int, wait_secs: float, reuse_capture: bool) -> dict:
    name = wpd_path.stem
    out_dir = DIFF_ROOT / name
    out_dir.mkdir(parents=True, exist_ok=True)

    if not reuse_capture or not (out_dir / "wp81_page_crop.png").is_file():
        run_wp81_capture(wpd_path, out_dir, display_num, wait_secs)

    # Render Page View & Reveal Codes View with wp-cli at exact matching viewport and 100 DPI.
    we_page = out_dir / "wordexact_page.png"
    we_reveal = out_dir / "wordexact_reveal.png"
    subprocess.run(
        [
            str(WP_CLI), "render",
            "--wpd", str(wpd_path),
            "--out", str(we_page),
            "--width", str(CROP_W),
            "--height", str(CROP_H),
            "--dpi", "100",
            "--page-origin-x", "0",
            "--page-origin-y", "0",
        ],
        check=True,
        stdout=subprocess.DEVNULL,
    )
    # Match live WP 8.1 Reveal Codes split height (~y=513 in 1024x768 -> y=414 in 568px crop -> ratio=0.271).
    subprocess.run(
        [
            str(WP_CLI), "render",
            "--wpd", str(wpd_path),
            "--out", str(we_reveal),
            "--width", str(CROP_W),
            "--height", str(CROP_H),
            "--dpi", "100",
            "--page-origin-x", "0",
            "--page-origin-y", "0",
            "--reveal-codes",
            "--reveal-codes-ratio", "0.271",
        ],
        check=True,
        stdout=subprocess.DEVNULL,
    )

    layout_raw = subprocess.check_output(
        [str(WP_CLI), "layout", "--wpd", str(wpd_path), "--dpi", "100"],
        text=True,
    )
    layout_json = json.loads(layout_raw)
    we_lines = [ln["text"] for ln in layout_json["lines"]]
    while we_lines and we_lines[-1] == "":
        we_lines.pop()

    wp_lines = extract_wp81_lines(out_dir / "wp81_saved.wpd")
    wrap_exact = wp_lines == we_lines
    wrap_mismatches = []
    if not wrap_exact:
        for idx in range(max(len(wp_lines), len(we_lines))):
            a = wp_lines[idx] if idx < len(wp_lines) else "<EOF>"
            b = we_lines[idx] if idx < len(we_lines) else "<EOF>"
            if a != b:
                wrap_mismatches.append({"line": idx, "wp81": a, "wordexact": b})

    rw, rh, ref_rgb = read_ppm(out_dir / "wp81_page_crop.png")
    gw, gh, got_rgb = read_ppm(we_page)
    assert (rw, rh) == (gw, gh), f"Size mismatch: {(rw, rh)} vs {(gw, gh)}"

    # Band analysis inside page margins area (skip x <= 101 so WP 8.1's 1px vertical cursor
    # at Pos 1.00" does not skew line-0 top/bottom band bounds).
    ref_bands = detect_ink_bands(rw, rh, ref_rgb, 102, rw - 20, 20, rh - 10)
    got_bands = detect_ink_bands(gw, gh, got_rgb, 102, gw - 20, 20, gh - 10)

    band_deltas = []
    for i in range(min(len(ref_bands), len(got_bands))):
        rb, gb = ref_bands[i], got_bands[i]
        band_deltas.append({
            "band": i,
            "dy_top": gb["y_top"] - rb["y_top"],
            "dy_bot": gb["y_bot"] - rb["y_bot"],
            "dy_centroid": round(gb["centroid_y"] - rb["centroid_y"], 2),
            "dx_left": gb["x_left"] - rb["x_left"],
            "dx_right": gb["x_right"] - rb["x_right"],
        })

    max_abs_dy = max((abs(d["dy_centroid"]) for d in band_deltas), default=0.0)
    max_abs_dx_l = max((abs(d["dx_left"]) for d in band_deltas), default=0)
    max_abs_dx_r = max((abs(d["dx_right"]) for d in band_deltas), default=0)

    ink_stats = black_ink_metrics(rw, rh, ref_rgb, got_rgb)
    mae = imagemagick_metric(out_dir / "wp81_page_crop.png", we_page, "MAE")
    rmse = imagemagick_metric(out_dir / "wp81_page_crop.png", we_page, "RMSE")

    make_overlay(rw, rh, ref_rgb, got_rgb, out_dir / "diff_overlay_page.png")
    subprocess.run(
        ["convert", str(out_dir / "wp81_page_crop.png"), str(we_page), "+append", str(out_dir / "side_by_side_page.png")],
        check=True,
    )
    subprocess.run(
        ["convert", str(out_dir / "wp81_reveal_crop.png"), str(we_reveal), "+append", str(out_dir / "side_by_side_reveal.png")],
        check=True,
    )

    result = {
        "fixture": str(wpd_path),
        "resolved_font": layout_json["resolved_font"],
        "loaded_faces": layout_json["loaded_faces"],
        "wp81_line_count": len(wp_lines),
        "wordexact_line_count": len(we_lines),
        "line_wrap_exact": wrap_exact,
        "wrap_mismatches": wrap_mismatches,
        "ref_band_count": len(ref_bands),
        "got_band_count": len(got_bands),
        "max_abs_dy_centroid_px": max_abs_dy,
        "max_abs_dx_left_px": max_abs_dx_l,
        "max_abs_dx_right_px": max_abs_dx_r,
        "band_deltas": band_deltas,
        "ink_metrics": ink_stats,
        "im_mae": mae,
        "im_rmse": rmse,
        "artifacts_dir": str(out_dir),
    }
    (out_dir / "report.json").write_text(json.dumps(result, indent=2) + "\n")
    return result


def main() -> int:
    parser = argparse.ArgumentParser(description="Phase 2 visual & line-wrap diff harness")
    parser.add_argument("fixtures", nargs="+", type=Path, help=".wpd fixtures to diff")
    parser.add_argument("--display", type=int, default=79, help="Xvfb display number")
    parser.add_argument("--wait", type=float, default=5.0, help="Seconds to wait for xwp launch")
    parser.add_argument("--reuse-capture", action="store_true", help="Reuse cached wp81 screenshots")
    args = parser.parse_args()

    if not WP_CLI.is_file():
        subprocess.run(["cargo", "build", "-p", "wp-cli"], cwd=REPO_ROOT, check=True)

    results = []
    for i, f in enumerate(args.fixtures):
        res = run_fixture(f, args.display + i, args.wait, args.reuse_capture)
        results.append(res)
        print(
            f"[{f.name}] font={res['resolved_font']} "
            f"wrap_exact={res['line_wrap_exact']} ({res['wordexact_line_count']}/{res['wp81_line_count']}) "
            f"bands={res['got_band_count']}/{res['ref_band_count']} "
            f"max_dy={res['max_abs_dy_centroid_px']}px "
            f"max_dxL={res['max_abs_dx_left_px']}px max_dxR={res['max_abs_dx_right_px']}px "
            f"f1_1px={res['ink_metrics']['f1_1px']} mae={res['im_mae']} rmse={res['im_rmse']}"
        )
        for m in res["wrap_mismatches"]:
            print(f"  MISMATCH L{m['line']}: wp81={m['wp81']!r} vs we={m['wordexact']!r}")
    # The figures above describe; this decides: exact line ends, rows and dark pixels against WP's
    # window, none below its floor.
    import gate_phase13_canvas as canvas_gate

    return 0 if canvas_gate.check_files(args.fixtures, WP_CLI, args.display) else 1


if __name__ == "__main__":
    raise SystemExit(main())
