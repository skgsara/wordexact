#!/usr/bin/env python3
"""Phase 3 live Xvfb GUI verification for wp-gui.

Pure Python 3 stdlib + Xvfb + xdotool + ImageMagick (import/convert/compare).
All screenshots, scratch .wpd files, and diffs stay inside gitignored reference/phase3_verify/.
"""

from __future__ import annotations

import argparse
import json
import os
import shutil
import signal
import subprocess
import sys
import time
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
OUT_DIR = REPO_ROOT / "reference" / "phase3_verify"
WP_GUI = REPO_ROOT / "target" / "debug" / "wp-gui"
WP_CLI = REPO_ROOT / "target" / "debug" / "wp-cli"
GATE_WPD = REPO_ROOT / "tests" / "fixtures" / "phase2_gate.wpd"
MULTIPAGE_WPD = REPO_ROOT / "tests" / "fixtures" / "phase5_multipage.wpd"

# Must match crates/wp-gui/src/main.rs and canvas.rs.
MENU_H = 26
TOOLBAR_H = 30
PROPBAR_H = 28
CANVAS_BEZEL_PX = 2
CANVAS_W = 850
CANVAS_H = 568
CANVAS_OFF_X = CANVAS_BEZEL_PX
CANVAS_OFF_Y = MENU_H + TOOLBAR_H + PROPBAR_H + CANVAS_BEZEL_PX


def rgb_bytes(path: Path, crop: str | None = None) -> tuple[int, int, bytes]:
    cmd = ["convert", str(path)]
    if crop:
        cmd.extend(["-crop", crop, "+repage"])
    dims = subprocess.check_output(
        ["identify", "-format", "%w %h", str(path)], text=True
    ).strip().split()
    w, h = int(dims[0]), int(dims[1])
    if crop:
        wh = crop.split("+", 1)[0]
        w, h = (int(v) for v in wh.split("x"))
    cmd.extend(["-colorspace", "sRGB", "-depth", "8", "rgb:-"])
    raw = subprocess.check_output(cmd)
    if len(raw) != w * h * 3:
        raise AssertionError(f"Expected {w*h*3} RGB bytes for {path} ({crop}), got {len(raw)}")
    return w, h, raw


def count_diff_pixels(a: bytes, b: bytes) -> int:
    if len(a) != len(b):
        raise AssertionError(f"Buffer length mismatch: {len(a)} vs {len(b)}")
    diff = 0
    for i in range(0, len(a), 3):
        if a[i] != b[i] or a[i + 1] != b[i + 1] or a[i + 2] != b[i + 2]:
            diff += 1
    return diff


def no_proofreading() -> Path:
    """Preferences without the marks of the proofreader, which a plain rendering does not have."""
    ini = OUT_DIR / "no_marks.ini"
    ini.write_text("[proofing]\nspell_as_you_go = false\ngrammar_as_you_go = false\n")
    return ini


def wait_for_window(env: dict[str, str], timeout: float = 10.0) -> str:
    deadline = time.monotonic() + timeout
    seen = ""  # found twice: the window of a program that has just ended may still be listed
    while time.monotonic() < deadline:
        res = subprocess.run(
            ["xdotool", "search", "--name", "wordexact"],
            env=env,
            capture_output=True,
            text=True,
        )
        ids = [line.strip() for line in res.stdout.splitlines() if line.strip()]
        if ids and ids[-1] == seen:
            return seen
        seen = ids[-1] if ids else ""
        time.sleep(0.15)
    raise RuntimeError("Timed out waiting for wordexact FLTK window in Xvfb")


def press_exit(wid: str, env: dict[str, str]) -> None:
    """Shift+Ctrl+F4. The program may be gone before xdotool has let go of the keys, and the X
    server would go on repeating them to the next program."""
    for what in (("key", "--window", wid, "ctrl+shift+F4"), ("keyup", "F4", "shift", "ctrl")):
        subprocess.run(["xdotool", *what], env=env, check=False, stderr=subprocess.DEVNULL)


def window_geom(wid: str, env: dict[str, str]) -> dict[str, int]:
    out = subprocess.check_output(
        ["xdotool", "getwindowgeometry", "--shell", wid], env=env, text=True
    )
    data: dict[str, int] = {}
    for line in out.splitlines():
        if "=" in line:
            k, v = line.split("=", 1)
            try:
                data[k] = int(v)
            except ValueError:
                pass
    return data


def count_color_pixels(rgb: bytes, target: tuple[int, int, int]) -> int:
    r, g, b = target
    n = 0
    for i in range(0, len(rgb), 3):
        if rgb[i] == r and rgb[i + 1] == g and rgb[i + 2] == b:
            n += 1
    return n


# Down arrow of the vertical scroll bar in the window, as in scripts/bench_vs_xwp.py.
SCROLL_ARROW = ("861", "616")
# A window laid over the text of the canvas for the covered case: place and size on the screen.
COVER = (60, 210, 220, 150)


def scroll_check(env: dict[str, str], case: str, covered: bool) -> None:
    """Scroll with the wheel and the arrow, then compare the screen with the program's picture."""
    dump = OUT_DIR / f"06_scroll_{case}_picture.png"
    proc = subprocess.Popen(
        [
            str(WP_GUI),
            "--canvas-size", f"{CANVAS_W}x{CANVAS_H}",
            "--hide-cursor",
            "--smoke-exit-ms", "6000",
            "--smoke-dump-canvas", str(dump),
            str(MULTIPAGE_WPD),
        ],
        env=env,
        stdout=subprocess.PIPE,
        text=True,
    )
    cover = None
    try:
        wid = wait_for_window(env)
        time.sleep(0.8)
        if covered:
            x, y, w, h = COVER
            cover = subprocess.Popen(["xclock", "-geometry", f"{w}x{h}+{x}+{y}"], env=env)
            time.sleep(0.8)
        xdo = lambda *a: subprocess.run(["xdotool", *a], env=env, check=True)
        xdo("mousemove", "--window", wid, "500", "150")
        # Wheel down and up: 36 pixels a step. Each step is drawn before the next.
        for button, times in (("5", 6), ("4", 2), ("5", 3)):
            for _ in range(times):
                xdo("click", button)
                time.sleep(0.06)
        xdo("mousemove", "--window", wid, *SCROLL_ARROW)
        for _ in range(5):
            xdo("click", "1")
            time.sleep(0.06)
        time.sleep(0.5)
        shot = OUT_DIR / f"06_scroll_{case}_screen.png"
        subprocess.run(["import", "-window", "root", str(shot)], env=env, check=True)
        geom = window_geom(wid, env)
        out, _ = proc.communicate(timeout=10)
    finally:
        if cover is not None:
            cover.kill()
            cover.wait(timeout=5)
        if proc.poll() is None:
            proc.kill()
            proc.wait(timeout=5)
    meta = json.loads(out.strip().splitlines()[-1])
    assert meta["frames_moved"] >= 14, f"{case}: only {meta['frames_moved']} of 16 scroll steps moved rows in the window"
    ox, oy = geom["X"] + CANVAS_OFF_X, geom["Y"] + CANVAS_OFF_Y
    _, _, live = rgb_bytes(shot, f"{CANVAS_W}x{CANVAS_H}+{ox}+{oy}")
    _, _, want = rgb_bytes(dump)
    # Not the part under the other window, which the screen shows instead.
    hidden = (0, 0, 0, 0)
    if covered:
        x, y, w, h = COVER
        hidden = (x - ox - 2, y - oy - 2, x - ox + w + 2, y - oy + h + 2)
    diff = 0
    for row in range(CANVAS_H):
        for col in range(CANVAS_W):
            if hidden[0] <= col < hidden[2] and hidden[1] <= row < hidden[3]:
                continue
            i = (row * CANVAS_W + col) * 3
            if live[i:i + 3] != want[i:i + 3]:
                diff += 1
    print(f"      {case}: frames_moved={meta['frames_moved']} diff_pixels={diff}")
    assert diff == 0, f"{case}: {diff} pixels of the screen are not the program's picture (see {shot} and {dump})"


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--display", type=int, default=89, help="X display number to use")
    args = parser.parse_args()

    if not WP_GUI.is_file() or not WP_CLI.is_file():
        print("Build wp-gui and wp-cli first: cargo build -p wp-gui -p wp-cli", file=sys.stderr)
        return 1

    if OUT_DIR.exists():
        shutil.rmtree(OUT_DIR)
    OUT_DIR.mkdir(parents=True, exist_ok=True)

    # 1. Headless reference dump for bit-exact fl_draw_image() blit comparison.
    dump_png = OUT_DIR / "dump_expected.png"
    dump_out = subprocess.check_output(
        [
            str(WP_GUI),
            "--canvas-size", f"{CANVAS_W}x{CANVAS_H}",
            "--reveal-codes",
            "--hide-cursor",
            "--dump-canvas", str(dump_png),
            str(GATE_WPD),
        ],
        text=True,
    ).strip()
    dump_meta = json.loads(dump_out)
    assert dump_meta["ok"] is True
    print(f"[1/5] Headless dump: {dump_meta['width']}x{dump_meta['height']} sha256={dump_meta['rgba_sha256'][:16]}...")

    display_num = args.display
    xvfb_log = open(OUT_DIR / "xvfb.log", "w")
    xvfb = subprocess.Popen(
        ["Xvfb", f":{display_num}", "-screen", "0", "1024x768x24", "-ac", "-noreset"],
        stdout=xvfb_log,
        stderr=subprocess.STDOUT,
    )
    env = dict(os.environ, DISPLAY=f":{display_num}")
    try:
        time.sleep(0.8)

        # 2. Launch wp-gui on phase2_gate.wpd and verify bit-exact fl_draw_image() parity.
        proc = subprocess.Popen(
            [
                str(WP_GUI),
                "--prefs", str(no_proofreading()),
                "--canvas-size", f"{CANVAS_W}x{CANVAS_H}",
                "--reveal-codes",
                "--hide-cursor",
                str(GATE_WPD),
            ],
            env=env,
        )
        try:
            wid = wait_for_window(env)
            time.sleep(0.8)
            geom = window_geom(wid, env)
            shot1 = OUT_DIR / "01_initial_reveal.png"
            subprocess.run(["import", "-window", wid, str(shot1)], env=env, check=True)
            crop_spec = f"{CANVAS_W}x{CANVAS_H}+{CANVAS_OFF_X}+{CANVAS_OFF_Y}"
            crop_png = OUT_DIR / "01_canvas_crop.png"
            subprocess.run(["convert", str(shot1), "-crop", crop_spec, "+repage", str(crop_png)], check=True)

            _, _, live_rgb = rgb_bytes(crop_png)
            _, _, exp_rgb = rgb_bytes(dump_png)
            diff_px = count_diff_pixels(live_rgb, exp_rgb)
            print(
                f"[2/5] Live X11 blit parity: window={geom.get('WIDTH')}x{geom.get('HEIGHT')} "
                f"crop={crop_spec} diff_pixels={diff_px}"
            )
            if diff_px != 0:
                diff_png = OUT_DIR / "01_blit_diff.png"
                subprocess.run(
                    ["compare", str(crop_png), str(dump_png), str(diff_png)],
                    check=False,
                )
                raise AssertionError(
                    f"Expected 0 differing pixels from fl_draw_image() blit, got {diff_px} (see {diff_png})"
                )

            press_exit(wid, env)
            rc1 = proc.wait(timeout=5)
            assert rc1 == 0, f"Expected clean exit 0 after Shift+Ctrl+F4, got {rc1}"
        finally:
            if proc.poll() is None:
                proc.kill()
                proc.wait(timeout=5)

        # 3. Smoke mode check under Xvfb.
        smoke_png = OUT_DIR / "smoke_canvas.png"
        smoke_out = subprocess.check_output(
            [
                str(WP_GUI),
                "--prefs", str(no_proofreading()),
                "--canvas-size", f"{CANVAS_W}x{CANVAS_H}",
                "--reveal-codes",
                "--hide-cursor",
                "--smoke-exit-ms", "600",
                "--smoke-dump-canvas", str(smoke_png),
                str(GATE_WPD),
            ],
            env=env,
            text=True,
        ).strip()
        smoke_meta = json.loads(smoke_out)
        assert smoke_meta["gui_drawn"] is True, f"Expected gui_drawn=true, got {smoke_meta}"
        assert smoke_meta["rgba_sha256"] == dump_meta["rgba_sha256"], (
            f"Smoke SHA mismatch: {smoke_meta['rgba_sha256']} vs {dump_meta['rgba_sha256']}"
        )
        print(f"[3/5] Smoke mode: gui_drawn={smoke_meta['gui_drawn']} draws={smoke_meta['draw_count']} sha256 match=OK")

        # 4. Interactive test: Alt+F3 toggle, bold typing, mouse drag selection, Ctrl+S save.
        scratch_wpd = OUT_DIR / "scratch.wpd"
        subprocess.run(
            [str(WP_CLI), "json"],
            input=json.dumps({"cmd": "save_wpd", "path": str(scratch_wpd)}) + "\n",
            text=True,
            check=True,
            stdout=subprocess.DEVNULL,
        )

        proc2 = subprocess.Popen(
            [
                str(WP_GUI),
                "--prefs", str(no_proofreading()),
                "--canvas-size", f"{CANVAS_W}x{CANVAS_H}",
                "--reveal-codes",
                str(scratch_wpd),
            ],
            env=env,
        )
        try:
            wid = wait_for_window(env)
            time.sleep(0.6)
            subprocess.run(["xdotool", "windowfocus", "--sync", wid], env=env, check=False)
            subprocess.run(["xdotool", "mousemove", "--window", wid, "200", "200"], env=env, check=True)
            time.sleep(0.1)
            subprocess.run(["xdotool", "click", "1"], env=env, check=True)
            time.sleep(0.25)

            shot_on = OUT_DIR / "02_reveal_on.png"
            subprocess.run(["import", "-window", wid, str(shot_on)], env=env, check=True)

            # Toggle Reveal Codes off via Alt+F3.
            subprocess.run(["xdotool", "key", "--window", wid, "alt+F3"], env=env, check=True)
            time.sleep(0.35)
            shot_off = OUT_DIR / "03_reveal_off.png"
            subprocess.run(["import", "-window", wid, str(shot_off)], env=env, check=True)

            bottom_crop = f"{CANVAS_W}x163+{CANVAS_OFF_X}+{CANVAS_OFF_Y + 405}"
            _, _, on_bot = rgb_bytes(shot_on, bottom_crop)
            _, _, off_bot = rgb_bytes(shot_off, bottom_crop)
            on_red = count_color_pixels(on_bot, (255, 0, 0))
            on_div = count_color_pixels(on_bot, (116, 116, 116))
            off_red = count_color_pixels(off_bot, (255, 0, 0))
            toggle_diff = count_diff_pixels(on_bot, off_bot)
            assert on_red >= 50, f"Expected Reveal Codes red cursor (>=50 px) when ON, got {on_red}"
            assert on_div > 1000, f"Expected split divider gray (>1000 px) when ON, got {on_div}"
            assert off_red == 0, f"Expected 0 red cursor px when Reveal Codes OFF, got {off_red}"
            assert toggle_diff > 10000, f"Expected large bottom-pane change on Alt+F3, got {toggle_diff}"

            # Toggle Reveal Codes back on via Alt+F3.
            subprocess.run(["xdotool", "key", "--window", wid, "alt+F3"], env=env, check=True)
            time.sleep(0.35)
            subprocess.run(["xdotool", "windowfocus", "--sync", wid], env=env, check=False)
            time.sleep(0.1)

            # Type formatted text with Ctrl+B bold toggle and Enter.
            subprocess.run(["xdotool", "type", "--window", wid, "--delay", "25", "Hello "], env=env, check=True)
            subprocess.run(["xdotool", "key", "--window", wid, "ctrl+b"], env=env, check=True)
            subprocess.run(["xdotool", "type", "--window", wid, "--delay", "25", "Motif"], env=env, check=True)
            subprocess.run(["xdotool", "key", "--window", wid, "ctrl+b"], env=env, check=True)
            subprocess.run(["xdotool", "key", "--window", wid, "Return"], env=env, check=True)
            subprocess.run(["xdotool", "type", "--window", wid, "--delay", "25", "Selection test"], env=env, check=True)
            time.sleep(0.35)
            shot_typed = OUT_DIR / "04_typed.png"
            subprocess.run(["import", "-window", wid, str(shot_typed)], env=env, check=True)

            shot_unselected = OUT_DIR / "05_unselected.png"
            subprocess.run(["import", "-window", wid, str(shot_unselected)], env=env, check=True)

            # Mouse drag across "Selection" on line 2 (~canvas y=128 -> win y=184, x=102..195).
            drag_y = CANVAS_OFF_Y + 128
            drag_x0 = CANVAS_OFF_X + 102
            drag_x1 = CANVAS_OFF_X + 195
            subprocess.run(
                [
                    "xdotool",
                    "mousemove", "--window", wid, str(drag_x0), str(drag_y),
                    "mousedown", "1",
                    "mousemove", "--window", wid, str(drag_x1), str(drag_y),
                    "mouseup", "1",
                ],
                env=env,
                check=True,
            )
            time.sleep(0.35)
            shot_sel = OUT_DIR / "05_selected.png"
            subprocess.run(["import", "-window", wid, str(shot_sel)], env=env, check=True)

            sel_band = f"260x30+{CANVAS_OFF_X + 95}+{CANVAS_OFF_Y + 114}"
            _, _, sel_rgb = rgb_bytes(shot_sel, sel_band)
            black_px = count_color_pixels(sel_rgb, (0, 0, 0))
            assert black_px > 400, f"Expected black selection highlight pixels, got {black_px}"

            # Reveal Codes shows [Select] too, in the gray of the other codes as WP does: one more code.
            reveal_band = f"{CANVAS_W}x160+{CANVAS_OFF_X}+{CANVAS_OFF_Y + CANVAS_H - 160}"
            _, _, rev_rgb = rgb_bytes(shot_sel, reveal_band)
            _, _, before_rgb = rgb_bytes(shot_unselected, reveal_band)
            more = count_color_pixels(rev_rgb, (193, 193, 193)) - count_color_pixels(before_rgb, (193, 193, 193))
            assert 300 < more < 1500, f"Expected a [Select] code in Reveal Codes, got {more} more gray pixels"

            # Save via Ctrl+S and quit cleanly via Shift+Ctrl+F4.
            subprocess.run(["xdotool", "key", "--window", wid, "ctrl+s"], env=env, check=True)
            time.sleep(0.4)
            press_exit(wid, env)
            rc = proc2.wait(timeout=5)
            assert rc == 0, f"Expected clean exit 0 after Shift+Ctrl+F4, got {rc}"
        finally:
            if proc2.poll() is None:
                proc2.kill()
                proc2.wait(timeout=5)

        inspect_out = subprocess.check_output(
            [str(WP_CLI), "inspect", "--wpd", str(scratch_wpd)], text=True
        )
        inspect_json = json.loads(inspect_out)
        expected_snippet = "Hello [Bold On]Motif[Bold Off][HRt]Selection test"
        if expected_snippet not in inspect_json["reveal_codes"]:
            raise AssertionError(
                f"Expected {expected_snippet!r} in saved Reveal Codes, got {inspect_json['reveal_codes']!r}"
            )
        print(
            f"[4/5] Interactive test: Alt+F3 diff={toggle_diff}px, "
            f"selection black_px={black_px}, [Select] more gray px={more}, "
            f"saved WPD={expected_snippet!r} -> OK"
        )
        # 5. Scrolling: the window moves the rows it shows (fl_scroll) and is sent only the strip
        #    that comes in. What is on the screen must be the program's own picture, also where
        #    another window covers a part of the rows that move.
        for case, covered in (("plain", False), ("covered", True)):
            scroll_check(env, case, covered)
        print("[5/5] Scrolling: the screen shows the program's picture after rows were moved in the window -> OK")
    finally:
        xvfb.send_signal(signal.SIGTERM)
        try:
            xvfb.wait(timeout=5)
        except subprocess.TimeoutExpired:
            xvfb.kill()
        xvfb_log.close()

    print("ALL PHASE 3 XVFB CHECKS PASSED!")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
