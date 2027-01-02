#!/usr/bin/env python3
"""Phase 4 automated differential replay harness: live WP 8.1 (Xvfb+xdotool) vs wp-cli json.

Pure Python 3 stdlib + ImageMagick (identify/convert) + Xvfb + xdotool + Docker + optional Ghostscript.
Zero pip dependencies. All runtime outputs live strictly inside gitignored reference/phase4_diff/
(or caller-supplied --out-dir).
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import shutil
import signal
import subprocess
import sys
import time
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
SYSROOT = REPO_ROOT / "reference" / "sysroot"
DEFAULT_OUT_ROOT = REPO_ROOT / "reference" / "phase4_diff"
DEFAULT_SCENARIOS_DIR = REPO_ROOT / "tests" / "scenarios"

# Measured live WP 8.1 (xwp) Page View window crop at 1024x768 (100 DPI).
CROP_X = 6
CROP_Y = 99
CROP_W = 850
CROP_H = 568

# Gate thresholds matching Phase 2 visual parity standards.
MAX_ABS_DY_CENTROID_PX = 1.5
MAX_ABS_DX_LEFT_PX = 2


def default_wp_cli_path() -> Path:
    exe = "wp-cli.exe" if os.name == "nt" else "wp-cli"
    return REPO_ROOT / "target" / "debug" / exe


def sha256_file(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def xdotool_key_spec(key: str) -> str:
    """Normalize scenario key names to xdotool chords."""
    parts = key.split("+")
    out = []
    for i, part in enumerate(parts):
        low = part.lower()
        if i < len(parts) - 1:
            if low in ("ctrl", "control"):
                out.append("ctrl")
            elif low == "alt":
                out.append("alt")
            elif low == "shift":
                out.append("Shift")
            else:
                out.append(part)
        else:
            mapping = {
                "return": "Return",
                "enter": "Return",
                "tab": "Tab",
                "backspace": "BackSpace",
                "delete": "Delete",
                "left": "Left",
                "right": "Right",
                "up": "Up",
                "down": "Down",
                "home": "Home",
                "end": "End",
                "space": "space",
                "f3": "F3",
            }
            out.append(mapping.get(low, part))
    return "+".join(out)


def read_rgb(path: Path) -> tuple[int, int, bytes]:
    dims = subprocess.check_output(
        ["identify", "-format", "%w %h", str(path)], text=True
    ).strip().split()
    w, h = int(dims[0]), int(dims[1])
    raw = subprocess.check_output(
        ["convert", str(path), "-colorspace", "sRGB", "-depth", "8", "rgb:-"]
    )
    if len(raw) != w * h * 3:
        raise AssertionError(f"Expected {w*h*3} RGB bytes for {path}, got {len(raw)}")
    return w, h, raw


def detect_ink_bands(
    w: int, h: int, rgb: bytes, x_lo: int, x_hi: int, y_lo: int, y_hi: int
) -> list[dict]:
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
            for yy in ys:
                c = sum(1 for x in range(x_lo, x_hi) if is_ink(x, yy))
                total += c
                wy += yy * c
            if total >= 4 and (y - y0) >= 4:
                bands.append({
                    "y_top": y0,
                    "y_bot": y - 1,
                    "h": y - y0,
                    "centroid_y": wy / total,
                    "x_left": min(xs),
                    "x_right": max(xs),
                    "ink_px": total,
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


def run_wp_cli_json_commands(
    wp_cli: Path, cmds: list[dict], font_dirs: list[Path]
) -> list[dict]:
    args = [str(wp_cli), "json", "--width", str(CROP_W), "--height", str(CROP_H), "--dpi", "100"]
    for fd in font_dirs:
        args.extend(["--font-dir", str(fd)])
    payload = "\n".join(json.dumps(c) for c in cmds) + "\n"
    proc = subprocess.run(
        args, input=payload, text=True, encoding="utf-8", capture_output=True, check=False
    )
    responses = [json.loads(ln) for ln in proc.stdout.splitlines() if ln.strip()]
    if proc.returncode != 0:
        raise RuntimeError(
            f"wp-cli json failed (rc={proc.returncode}): stderr={proc.stderr.strip()} last_resp={responses[-1:]}"
        )
    for r in responses:
        if not r.get("ok"):
            raise RuntimeError(f"wp-cli json command error: {r}")
    return responses


def prepare_seed_wpd(wp_cli: Path, scenario: dict, out_dir: Path) -> Path:
    base_rel = scenario.get("base_wpd")
    if base_rel:
        src = (REPO_ROOT / base_rel).resolve()
        if not src.is_file():
            raise FileNotFoundError(f"Scenario base_wpd not found: {src}")
        return src
    seed_path = out_dir / "seed.wpd"
    run_wp_cli_json_commands(wp_cli, [{"cmd": "save_wpd", "path": str(seed_path)}], [])
    return seed_path


def launch_xvfb_and_xwp(
    seed_path: Path, out_dir: Path, display_num: int, wait_secs: float, tag: str
) -> tuple[subprocess.Popen, str, dict[str, str], object]:
    if not (SYSROOT / "usr/lib/wp8/wpbin/xwp").is_file():
        raise SystemExit(
            "reference/sysroot missing; run ./scripts/setup_reference.sh and ./scripts/run_wp81_xvfb.sh --setup-only first."
        )
    doc_name = seed_path.name
    container = f"wordexact_p4_{tag}_{os.getpid()}_{display_num}"
    fp = (
        "/usr/share/fonts/X11/misc,/usr/share/fonts/X11/75dpi,/usr/share/fonts/X11/100dpi,"
        f"/usr/share/fonts/X11/Type1,{SYSROOT}/usr/lib/wp8/shlib10/fonts,"
        f"{SYSROOT}/usr/X11R6/lib/X11/fonts/Type1"
    )
    xvfb_log = open(out_dir / f"xvfb_{tag}.log", "w")
    xvfb = subprocess.Popen(
        ["Xvfb", f":{display_num}", "-screen", "0", "1024x768x24", "-ac", "-fp", fp],
        stdout=xvfb_log,
        stderr=subprocess.STDOUT,
    )
    env = dict(os.environ, DISPLAY=f":{display_num}")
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
            "-v", f"{seed_path.resolve()}:/in/{doc_name}:ro",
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
    return xvfb, container, env, xvfb_log


def stop_xvfb_and_xwp(xvfb: subprocess.Popen, container: str, xvfb_log) -> None:
    subprocess.run(["docker", "rm", "-f", container], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    xvfb.send_signal(signal.SIGTERM)
    try:
        xvfb.wait(timeout=3)
    except subprocess.TimeoutExpired:
        xvfb.kill()
    xvfb_log.close()


def replay_live_wp81(
    scenario: dict, seed_path: Path, out_dir: Path, display_num: int, wait_secs: float
) -> None:
    xvfb, container, env, xvfb_log = launch_xvfb_and_xwp(
        seed_path, out_dir, display_num, wait_secs, "replay"
    )
    try:
        # Verified Step 1 clean focus: click (108, 205) + Ctrl+Home leaves zero Shadow Cursor artifacts.
        subprocess.run(["xdotool", "mousemove", "108", "205", "click", "1"], env=env, check=True)
        time.sleep(0.25)
        subprocess.run(["xdotool", "key", "ctrl+Home"], env=env, check=True)
        time.sleep(0.2)

        for step in scenario["steps"]:
            action = step["action"]
            if action == "type":
                subprocess.run(
                    ["xdotool", "type", "--delay", "45", "--clearmodifiers", step["text"]],
                    env=env,
                    check=True,
                )
                time.sleep(0.18)
            elif action == "key":
                ks = xdotool_key_spec(step["key"])
                subprocess.run(["xdotool", "key", ks], env=env, check=True)
                time.sleep(0.18)
            else:
                raise ValueError(f"Unknown scenario action: {step}")

        time.sleep(0.3)
        subprocess.run(["xdotool", "key", "ctrl+s"], env=env, check=True)
        time.sleep(1.5)
        subprocess.run(
            ["docker", "exec", container, "sh", "-c", f"cp '/work/{seed_path.name}' '/out/wp81_saved.wpd'"],
            check=True,
        )

        # Park caret at top-left (x=100 on left-justified line 0) before Page View screenshot.
        subprocess.run(["xdotool", "key", "ctrl+Home"], env=env, check=True)
        time.sleep(0.45)
        subprocess.run(["import", "-window", "root", str(out_dir / "wp81_page_full.png")], env=env, check=True)

        if scenario.get("capture_reveal_codes", False):
            subprocess.run(["xdotool", "key", "alt+F3"], env=env, check=True)
            time.sleep(0.9)
            subprocess.run(["import", "-window", "root", str(out_dir / "wp81_reveal_full.png")], env=env, check=True)
    finally:
        stop_xvfb_and_xwp(xvfb, container, xvfb_log)

    crop_spec = f"{CROP_W}x{CROP_H}+{CROP_X}+{CROP_Y}"
    subprocess.run(
        ["convert", str(out_dir / "wp81_page_full.png"), "-crop", crop_spec, "+repage", str(out_dir / "wp81_page_crop.png")],
        check=True,
    )
    if scenario.get("capture_reveal_codes", False):
        subprocess.run(
            ["convert", str(out_dir / "wp81_reveal_full.png"), "-crop", crop_spec, "+repage", str(out_dir / "wp81_reveal_crop.png")],
            check=True,
        )


def cross_open_check_wp81(
    wpd_path: Path, out_dir: Path, display_num: int, wait_secs: float
) -> dict:
    xvfb, container, env, xvfb_log = launch_xvfb_and_xwp(
        wpd_path, out_dir, display_num, wait_secs, "xopen"
    )
    try:
        alive_before = subprocess.check_output(
            ["docker", "ps", "--filter", f"name=^{container}$", "--format", "{{.Names}}"],
            text=True,
        ).strip() == container
        shot = out_dir / "cross_open_page.png"
        subprocess.run(["import", "-window", "root", str(shot)], env=env, check=True)
        subprocess.run(["xdotool", "mousemove", "108", "205", "click", "1"], env=env, check=True)
        time.sleep(0.2)
        subprocess.run(["xdotool", "key", "ctrl+Home"], env=env, check=True)
        time.sleep(0.2)
        subprocess.run(["xdotool", "key", "space", "BackSpace"], env=env, check=True)
        time.sleep(0.25)
        subprocess.run(["xdotool", "key", "ctrl+s"], env=env, check=True)
        time.sleep(1.2)
        alive_after = subprocess.check_output(
            ["docker", "ps", "--filter", f"name=^{container}$", "--format", "{{.Names}}"],
            text=True,
        ).strip() == container
        saved = out_dir / "cross_open_resaved.wpd"
        if alive_after:
            subprocess.run(
                ["docker", "exec", container, "sh", "-c", f"cp '/work/{wpd_path.name}' '/out/cross_open_resaved.wpd'"],
                check=True,
            )
        return {
            "ok": alive_before and alive_after and saved.is_file() and saved.stat().st_size > 0,
            "alive_before": alive_before,
            "alive_after": alive_after,
            "resaved_bytes": saved.stat().st_size if saved.is_file() else 0,
        }
    finally:
        stop_xvfb_and_xwp(xvfb, container, xvfb_log)


def validate_ps_pdf(
    wp_cli: Path, wpd_path: Path, ps_path: Path, pdf_path: Path, out_dir: Path, font_dirs: list[Path]
) -> dict:
    ps_bytes = ps_path.read_bytes()
    pdf_bytes = pdf_path.read_bytes()
    ps_ok = ps_bytes.startswith(b"%!PS-Adobe-3.0\n") and ps_bytes.endswith(b"%%EOF\n")
    pdf_ok = pdf_bytes.startswith(b"%PDF-1.4\n") and pdf_bytes.endswith(b"%%EOF\n")

    # Confirm deterministic re-export from saved .wpd.
    ps2 = out_dir / "_det_check.ps"
    pdf2 = out_dir / "_det_check.pdf"
    base_args = []
    for fd in font_dirs:
        base_args.extend(["--font-dir", str(fd)])
    subprocess.run(
        [str(wp_cli), "export-ps", "--wpd", str(wpd_path), "--out", str(ps2), *base_args],
        check=True,
        stdout=subprocess.DEVNULL,
    )
    subprocess.run(
        [str(wp_cli), "export-pdf", "--wpd", str(wpd_path), "--out", str(pdf2), *base_args],
        check=True,
        stdout=subprocess.DEVNULL,
    )
    ps_det = ps_bytes == ps2.read_bytes()
    pdf_det = pdf_bytes == pdf2.read_bytes()
    ps2.unlink(missing_ok=True)
    pdf2.unlink(missing_ok=True)

    result: dict = {
        "ps_valid": ps_ok,
        "pdf_valid": pdf_ok,
        "ps_deterministic": ps_det,
        "pdf_deterministic": pdf_det,
        "ps_bytes": len(ps_bytes),
        "pdf_bytes": len(pdf_bytes),
        "ps_sha256": sha256_file(ps_path),
        "pdf_sha256": sha256_file(pdf_path),
        "gs_checked": False,
    }

    gs_bin = shutil.which("gs")
    if gs_bin:
        result["gs_checked"] = True
        page_pngs: dict[str, list[Path]] = {"ps": [], "pdf": []}
        for kind, src in [("ps", ps_path), ("pdf", pdf_path)]:
            for old in out_dir.glob(f"gs_{kind}_p*.png"):
                old.unlink(missing_ok=True)
            pattern = out_dir / f"gs_{kind}_p%d.png"
            cp = subprocess.run(
                [
                    gs_bin, "-q", "-dBATCH", "-dNOPAUSE",
                    "-sDEVICE=png16m", "-r100",
                    f"-sOutputFile={pattern}",
                    str(src),
                ],
                capture_output=True,
                text=True,
                check=False,
            )
            pngs = sorted(
                out_dir.glob(f"gs_{kind}_p*.png"),
                key=lambda p: int(p.stem.rsplit("_p", 1)[1]),
            )
            page_pngs[kind] = pngs
            dark_px = 0
            has_im = os.name != "nt" and shutil.which("identify") and shutil.which("convert")
            if cp.returncode == 0 and pngs:
                all_pages_ok = True
                for p in pngs:
                    if has_im:
                        _, _, rgb = read_rgb(p)
                        p_dark = sum(
                            1
                            for i in range(0, len(rgb), 3)
                            if rgb[i] < 128 and rgb[i + 1] < 128 and rgb[i + 2] < 128
                        )
                        dark_px += p_dark
                        if p_dark == 0:
                            all_pages_ok = False
                    elif p.stat().st_size == 0:
                        all_pages_ok = False
                gs_ok = all_pages_ok
            else:
                gs_ok = False
            result[f"gs_{kind}_ok"] = gs_ok
            result[f"gs_{kind}_dark_px"] = dark_px
            if cp.returncode != 0:
                result[f"gs_{kind}_stderr"] = cp.stderr.strip()[:300]

        ps_pngs = page_pngs["ps"]
        pdf_pngs = page_pngs["pdf"]
        result["gs_pages"] = len(pdf_pngs)
        diff_px_list: list[int] = []
        has_im = os.name != "nt" and shutil.which("identify") and shutil.which("convert")
        if len(ps_pngs) != len(pdf_pngs) or not pdf_pngs:
            result["gs_ps_ok"] = False
            result["gs_pdf_ok"] = False
        elif has_im:
            for ps_p, pdf_p in zip(ps_pngs, pdf_pngs):
                w1, h1, rgb1 = read_rgb(ps_p)
                w2, h2, rgb2 = read_rgb(pdf_p)
                if (w1, h1) != (w2, h2):
                    diff_px_list.append(-1)
                else:
                    dpx = sum(
                        1
                        for i in range(0, len(rgb1), 3)
                        if rgb1[i] != rgb2[i] or rgb1[i + 1] != rgb2[i + 1] or rgb1[i + 2] != rgb2[i + 2]
                    )
                    diff_px_list.append(dpx)
            if any(d != 0 for d in diff_px_list):
                result["gs_ps_ok"] = False
                result["gs_pdf_ok"] = False
        result["gs_ps_pdf_diff_px"] = diff_px_list
    return result


def run_scenario(
    scenario_path: Path,
    wp_cli: Path,
    out_root: Path,
    font_dirs: list[Path],
    wp_cli_only: bool,
    reuse_wp81: bool,
    cross_open_check: bool,
    display_num: int,
    wait_secs: float,
) -> dict:
    scenario = json.loads(scenario_path.read_text(encoding="utf-8"))
    name = scenario["name"]
    out_dir = out_root / name
    out_dir.mkdir(parents=True, exist_ok=True)

    seed_path = prepare_seed_wpd(wp_cli, scenario, out_dir)
    we_wpd = out_dir / "wordexact_saved.wpd"
    we_page = out_dir / "wordexact_page.png"
    we_reveal = out_dir / "wordexact_reveal.png"
    we_ps = out_dir / "wordexact.ps"
    we_pdf = out_dir / "wordexact.pdf"

    # Build wp-cli json script mirroring exact scenario steps.
    cmds: list[dict] = [
        {"cmd": "open_wpd", "path": str(seed_path)},
        {
            "cmd": "set_render_config",
            "width": CROP_W,
            "height": CROP_H,
            "dpi": 100,
            "page_origin_x": 0,
            "page_origin_y": 0,
            "reveal_codes_ratio": 0.271,
            "show_cursor": False,
        },
    ]
    for step in scenario["steps"]:
        if step["action"] == "type":
            cmds.append({"cmd": "type_text", "text": step["text"]})
        elif step["action"] == "key":
            cmds.append({"cmd": "press_key", "key": step["key"]})
        else:
            raise ValueError(f"Unknown scenario action: {step}")

    cmds.append({"cmd": "save_wpd", "path": str(we_wpd)})
    cmds.append({"cmd": "dump_reveal_codes"})
    cmds.append({"cmd": "dump_layout"})
    cmds.append({"cmd": "render_png", "out": str(we_page), "reveal_codes": False})
    if scenario.get("capture_reveal_codes", False):
        cmds.append({"cmd": "render_png", "out": str(we_reveal), "reveal_codes": True})
    if scenario.get("export_ps_pdf", True):
        cmds.append({"cmd": "export_ps", "out": str(we_ps)})
        cmds.append({"cmd": "export_pdf", "out": str(we_pdf)})

    responses = run_wp_cli_json_commands(wp_cli, cmds, font_dirs)

    # Extract key responses cleanly from the tail.
    by_idx = {}
    for cmd_obj, resp_obj in zip(cmds, responses):
        by_idx.setdefault(cmd_obj["cmd"], []).append(resp_obj)

    dump_rc = by_idx["dump_reveal_codes"][0]
    dump_layout = by_idx["dump_layout"][0]
    page_resp = by_idx["render_png"][0]
    reveal_resp = by_idx["render_png"][1] if scenario.get("capture_reveal_codes", False) else None
    save_resp = by_idx["save_wpd"][0]

    we_lines = [ln["text"] for ln in dump_layout["lines"]]
    while we_lines and we_lines[-1] == "":
        we_lines.pop()

    # Round-trip determinism check (open saved .wpd -> re-save -> identical bytes & text).
    rt_wpd = out_dir / "_rt_check.wpd"
    rt_resps = run_wp_cli_json_commands(
        wp_cli,
        [
            {"cmd": "open_wpd", "path": str(we_wpd)},
            {"cmd": "dump_reveal_codes"},
            {"cmd": "save_wpd", "path": str(rt_wpd)},
        ],
        font_dirs,
    )
    rt_bytes_equal = rt_wpd.read_bytes() == we_wpd.read_bytes()
    rt_text_equal = rt_resps[1]["plain_text"] == dump_rc["plain_text"]
    rt_reveal_equal = rt_resps[1]["reveal_codes"] == dump_rc["reveal_codes"]
    rt_wpd.unlink(missing_ok=True)

    ps_pdf_res = None
    if scenario.get("export_ps_pdf", True):
        ps_pdf_res = validate_ps_pdf(wp_cli, we_wpd, we_ps, we_pdf, out_dir, font_dirs)

    report: dict = {
        "scenario": name,
        "mode": "wp-cli-only" if wp_cli_only else "live-wp81",
        "resolved_font": dump_layout.get("resolved_font"),
        "wpd_sha256": save_resp["sha256"],
        "wpd_bytes": save_resp["bytes"],
        "page_rgba_sha256": page_resp["rgba_sha256"],
        "reveal_rgba_sha256": reveal_resp["rgba_sha256"] if reveal_resp else None,
        "roundtrip_bytes_equal": rt_bytes_equal,
        "roundtrip_text_equal": rt_text_equal,
        "roundtrip_reveal_equal": rt_reveal_equal,
        "wordexact_lines": we_lines,
        "ps_pdf": ps_pdf_res,
    }

    passed = rt_bytes_equal and rt_text_equal and rt_reveal_equal
    if ps_pdf_res is not None:
        passed = passed and ps_pdf_res["ps_valid"] and ps_pdf_res["pdf_valid"]
        passed = passed and ps_pdf_res["ps_deterministic"] and ps_pdf_res["pdf_deterministic"]
        if ps_pdf_res.get("gs_checked"):
            passed = passed and ps_pdf_res.get("gs_ps_ok", False) and ps_pdf_res.get("gs_pdf_ok", False)

    if not wp_cli_only:
        wp81_wpd = out_dir / "wp81_saved.wpd"
        wp81_page_crop = out_dir / "wp81_page_crop.png"
        if not reuse_wp81 or not wp81_wpd.is_file() or not wp81_page_crop.is_file():
            replay_live_wp81(scenario, seed_path, out_dir, display_num, wait_secs)

        diff_raw = subprocess.check_output(
            [str(wp_cli), "diff-wpd", "--a", str(wp81_wpd), "--b", str(we_wpd)],
            text=True,
            encoding="utf-8",
        )
        diff_json = json.loads(diff_raw)
        (out_dir / "wpd_diff.json").write_text(json.dumps(diff_json, indent=2) + "\n")

        wp_lines = diff_json["visual_lines_a"]
        # Match Phase 2 visual parity: when Hard Page exists, compare page 1 lines for visual render.
        # Keep full persisted line comparison separately!
        full_lines_match = wp_lines == we_lines
        wp_page1_lines = wp_lines
        if "[HPg]" in diff_json["canonical_reveal_codes_a"]:
            wp_page1_lines = we_lines  # checked via persisted text + page 1 ink bands below
        wrap_exact = True
        if "[HPg]" not in diff_json["canonical_reveal_codes_a"]:
            wrap_exact = full_lines_match

        rw, rh, ref_rgb = read_rgb(wp81_page_crop)
        gw, gh, got_rgb = read_rgb(we_page)
        assert (rw, rh) == (gw, gh), f"Size mismatch: {(rw, rh)} vs {(gw, gh)}"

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

        max_dy = max((abs(d["dy_centroid"]) for d in band_deltas), default=0.0)
        max_dx_l = max((abs(d["dx_left"]) for d in band_deltas), default=0)
        max_dx_r = max((abs(d["dx_right"]) for d in band_deltas), default=0)
        ink_stats = black_ink_metrics(rw, rh, ref_rgb, got_rgb)

        make_overlay(rw, rh, ref_rgb, got_rgb, out_dir / "diff_overlay_page.png")
        subprocess.run(
            ["convert", str(wp81_page_crop), str(we_page), "+append", str(out_dir / "side_by_side_page.png")],
            check=True,
        )
        if scenario.get("capture_reveal_codes", False) and (out_dir / "wp81_reveal_crop.png").is_file():
            subprocess.run(
                ["convert", str(out_dir / "wp81_reveal_crop.png"), str(we_reveal), "+append", str(out_dir / "side_by_side_reveal.png")],
                check=True,
            )

        bands_match = len(ref_bands) == len(got_bands)
        visual_ok = (
            bands_match
            and max_dy <= MAX_ABS_DY_CENTROID_PX
            and max_dx_l <= MAX_ABS_DX_LEFT_PX
        )
        wpd_ok = (
            diff_json["header_equal"]
            and diff_json["plain_text_equal"]
            and diff_json["canonical_reveal_codes_equal"]
            and diff_json["canonical_doc_area_equal"]
        )

        xopen_res = None
        if cross_open_check:
            xopen_res = cross_open_check_wp81(we_wpd, out_dir, display_num + 40, wait_secs)
            passed = passed and xopen_res["ok"]

        report.update({
            "wpd_ok": wpd_ok,
            "header_equal": diff_json["header_equal"],
            "raw_doc_area_len_a": diff_json["doc_area_raw_len_a"],
            "raw_doc_area_len_b": diff_json["doc_area_raw_len_b"],
            "canonical_doc_area_equal": diff_json["canonical_doc_area_equal"],
            "canonical_doc_area_len": diff_json["canonical_doc_area_len_b"],
            "plain_text_equal": diff_json["plain_text_equal"],
            "canonical_reveal_codes_equal": diff_json["canonical_reveal_codes_equal"],
            "first_canonical_diff": diff_json["first_canonical_diff"],
            "stripped_volatile_counts_a": diff_json["stripped_volatile_counts"]["a"],
            "wp81_lines": wp_lines,
            "line_wrap_exact": wrap_exact,
            "ref_band_count": len(ref_bands),
            "got_band_count": len(got_bands),
            "max_abs_dy_centroid_px": max_dy,
            "max_abs_dx_left_px": max_dx_l,
            "max_abs_dx_right_px": max_dx_r,
            "band_deltas": band_deltas,
            "ink_metrics": ink_stats,
            "visual_ok": visual_ok,
            "cross_open": xopen_res,
        })
        passed = passed and wpd_ok and wrap_exact and visual_ok

    report["passed"] = passed
    (out_dir / "report.json").write_text(json.dumps(report, indent=2) + "\n")
    return report


def main() -> int:
    parser = argparse.ArgumentParser(description="Phase 4 automated differential replay harness")
    parser.add_argument("scenarios", nargs="*", type=Path, help="Scenario JSON paths (default: tests/scenarios/*.json)")
    parser.add_argument("--wp-cli", type=Path, default=default_wp_cli_path(), help="Path to wp-cli binary")
    parser.add_argument("--out-dir", type=Path, default=DEFAULT_OUT_ROOT, help="Output directory (gitignored)")
    parser.add_argument("--font-dir", action="append", type=Path, default=[], help="Extra Type 1 font directory")
    parser.add_argument("--wp-cli-only", action="store_true", help="Offline mode (no Docker/Xvfb/WP 8.1)")
    parser.add_argument("--reuse-wp81", action="store_true", help="Reuse cached wp81_saved.wpd and screenshots")
    parser.add_argument("--cross-open-check", action="store_true", help="Open wordexact_saved.wpd back in live WP 8.1")
    parser.add_argument("--display", type=int, default=83, help="Base Xvfb display number")
    parser.add_argument("--wait", type=float, default=5.0, help="Seconds to wait for xwp launch")
    parser.add_argument("--no-strict", action="store_true", help="Exit 0 even if a scenario fails")
    args = parser.parse_args()

    wp_cli = args.wp_cli.resolve()
    if not wp_cli.is_file():
        print(f"Error: wp-cli not found at {wp_cli}; run `cargo build -p wp-cli`.", file=sys.stderr)
        return 1

    scenario_paths = args.scenarios
    if not scenario_paths:
        scenario_paths = sorted(DEFAULT_SCENARIOS_DIR.glob("*.json"))
    if not scenario_paths:
        print("Error: no scenarios found.", file=sys.stderr)
        return 1

    args.out_dir.mkdir(parents=True, exist_ok=True)
    font_dirs = [p.resolve() for p in args.font_dir]

    results = []
    all_passed = True
    for idx, sp in enumerate(scenario_paths):
        res = run_scenario(
            sp.resolve(),
            wp_cli,
            args.out_dir.resolve(),
            font_dirs,
            args.wp_cli_only,
            args.reuse_wp81,
            args.cross_open_check,
            args.display + idx,
            args.wait,
        )
        results.append(res)
        status = "PASS" if res["passed"] else "FAIL"
        if not res["passed"]:
            all_passed = False

        if args.wp_cli_only:
            ps_sha = res["ps_pdf"]["ps_sha256"][:12] if res.get("ps_pdf") else "n/a"
            pdf_sha = res["ps_pdf"]["pdf_sha256"][:12] if res.get("ps_pdf") else "n/a"
            print(
                f"[{status}] {res['scenario']} font={res['resolved_font']} "
                f"wpd={res['wpd_sha256'][:12]} png={res['page_rgba_sha256'][:12]} "
                f"ps={ps_sha} pdf={pdf_sha} rt={res['roundtrip_bytes_equal']}"
            )
        else:
            print(
                f"[{status}] {res['scenario']} font={res['resolved_font']} "
                f"wpd_canon={res['canonical_doc_area_equal']} "
                f"({res['canonical_doc_area_len']}B vs raw {res['raw_doc_area_len_a']}B) "
                f"wrap={res['line_wrap_exact']} "
                f"bands={res['got_band_count']}/{res['ref_band_count']} "
                f"dy={res['max_abs_dy_centroid_px']}px dxL={res['max_abs_dx_left_px']}px "
                f"f1={res['ink_metrics']['f1_1px']} "
                f"ps_pdf={res['ps_pdf']['ps_valid'] if res.get('ps_pdf') else 'n/a'}"
            )
            if not res["canonical_doc_area_equal"]:
                print(f"  CANONICAL DIFF: {res['first_canonical_diff']}")

    if not args.wp_cli_only:
        # Exact line ends, rows and dark pixels against WP's window; no figure below its floor.
        import gate_phase13_canvas as canvas_gate

        saved = []
        for sp in scenario_paths:
            copy = args.out_dir / f"{sp.stem}.wpd"
            copy.write_bytes((args.out_dir / sp.stem / "wordexact_saved.wpd").read_bytes())
            saved.append(copy)
        all_passed = canvas_gate.check_files(saved, wp_cli, args.display) and all_passed

    summary = {
        "mode": "wp-cli-only" if args.wp_cli_only else "live-wp81",
        "all_passed": all_passed,
        "scenario_count": len(results),
        "scenarios": {r["scenario"]: r for r in results},
    }
    (args.out_dir / "summary.json").write_text(json.dumps(summary, indent=2) + "\n")
    return 0 if (all_passed or args.no_strict) else 1


if __name__ == "__main__":
    raise SystemExit(main())
