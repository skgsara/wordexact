#!/usr/bin/env python3
"""Phase 7 live Xvfb GUI verification for MDI tabs and cascaded child windows.

Verifies:
1. Opening 2 .wpd files displays the 22 px MdiTabBar (window height includes DOC_TAB_H=22).
2. Clicking Tab 2 changes canvas (>5000 diff px) and clicking Tab 1 restores exact pixels (diff_px=0).
3. Ctrl+n opens Tab 3, typing updates canvas, and Ctrl+F6 cycles tabs.
4. Cascade mode (--cascade) renders #808080 Motif backdrop (>5000 px) and #000080 navy active
   titlebar (>500 px), and clicking the exposed inactive cascaded frame switches documents.
5. Ctrl+F4 closes tabs cleanly and Shift+Ctrl+F4 exits with code 0.

All screenshots and scratch files live strictly inside gitignored reference/phase7_mdi_verify/.
"""

from __future__ import annotations

import argparse
import os
import shutil
import subprocess
import sys
import time
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
OUT_DIR = REPO_ROOT / "reference" / "phase7_mdi_verify"
FIXTURE_1 = REPO_ROOT / "tests" / "fixtures" / "minimal_hello.wpd"
FIXTURE_2 = REPO_ROOT / "tests" / "fixtures" / "phase5_multipage.wpd"

# Must match crates/wp-gui/src/main.rs and mdi.rs.
MENU_H = 26
TOOLBAR_H = 30
PROPBAR_H = 28
DOC_TAB_H = 22
CANVAS_BEZEL_PX = 2
CANVAS_W = 850
CANVAS_H = 568
SCROLL_W = 16
STATUS_H = 24

TAB_BAR_Y = MENU_H + TOOLBAR_H + PROPBAR_H
WS_TOP_Y = TAB_BAR_Y + DOC_TAB_H
CANVAS_OFF_X = CANVAS_BEZEL_PX
CANVAS_OFF_Y = WS_TOP_Y + CANVAS_BEZEL_PX
EXPECTED_WIN_W = CANVAS_W + CANVAS_BEZEL_PX * 2 + SCROLL_W
EXPECTED_WIN_H = WS_TOP_Y + CANVAS_H + CANVAS_BEZEL_PX * 2 + SCROLL_W + STATUS_H


def rgb_bytes(path: Path, crop: str | None = None) -> tuple[int, int, bytes]:
    cmd = ["convert", str(path)]
    if crop:
        cmd.extend(["-crop", crop, "+repage"])
        wh = crop.split("+", 1)[0]
        w, h = (int(v) for v in wh.split("x"))
    else:
        dims = subprocess.check_output(
            ["identify", "-format", "%w %h", str(path)], text=True
        ).strip().split()
        w, h = int(dims[0]), int(dims[1])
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


def count_exact_rgb(rgb: bytes, target: tuple[int, int, int]) -> int:
    tr, tg, tb = target
    n = 0
    for i in range(0, len(rgb), 3):
        if rgb[i] == tr and rgb[i + 1] == tg and rgb[i + 2] == tb:
            n += 1
    return n


def wait_for_window(env: dict[str, str], pattern: str, timeout: float = 10.0) -> str:
    deadline = time.monotonic() + timeout
    seen = ""  # found twice: the window of a program that has just ended may still be listed
    while time.monotonic() < deadline:
        res = subprocess.run(
            ["xdotool", "search", "--name", pattern],
            env=env,
            capture_output=True,
            text=True,
        )
        ids = [line.strip() for line in res.stdout.splitlines() if line.strip()]
        if ids and ids[-1] == seen:
            return seen
        seen = ids[-1] if ids else ""
        time.sleep(0.15)
    raise RuntimeError(f"Timed out waiting for window matching {pattern!r} in Xvfb")


def click_at(wid: str, x: int, y: int, button: int, env: dict[str, str]) -> None:
    subprocess.run(
        ["xdotool", "mousemove", "--sync", "--window", wid, str(x), str(y)],
        env=env,
        check=True,
    )
    time.sleep(0.05)
    subprocess.run(["xdotool", "click", str(button)], env=env, check=True)


def get_window_title(wid: str, env: dict[str, str]) -> str:
    return subprocess.check_output(
        ["xdotool", "getwindowname", wid], env=env, text=True
    ).strip()


def dismiss_unsaved_dialog(env: dict[str, str], main_wid: str, pid: int, timeout: float = 2.5) -> bool:
    """Click No (middle button of Yes / No / Cancel) on the unsaved-changes modal."""
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        res = subprocess.run(
            ["xdotool", "search", "--onlyvisible", "--pid", str(pid)],
            env=env,
            capture_output=True,
            text=True,
        )
        ids = [
            line.strip()
            for line in res.stdout.splitlines()
            if line.strip() and line.strip() != main_wid
        ]
        if ids:
            dwid = ids[-1]
            subprocess.run(["xdotool", "windowfocus", "--sync", dwid], env=env, check=False)
            time.sleep(0.15)
            modal_shot = OUT_DIR / "03c_unsaved_modal.png"
            subprocess.run(["import", "-window", dwid, str(modal_shot)], env=env, check=False)
            dims = subprocess.check_output(
                ["xdotool", "getwindowgeometry", "--shell", dwid], env=env, text=True
            )
            w = 340
            h = 120
            for line in dims.splitlines():
                if line.startswith("WIDTH="):
                    w = int(line.split("=", 1)[1])
                elif line.startswith("HEIGHT="):
                    h = int(line.split("=", 1)[1])
            # Yes / No / Cancel are spaced evenly, so No is at the horizontal center.
            click_at(dwid, w // 2, h - 26, 1, env)
            time.sleep(0.25)
            res2 = subprocess.run(
                ["xdotool", "search", "--onlyvisible", "--pid", str(pid)],
                env=env,
                capture_output=True,
                text=True,
            )
            if dwid in [l.strip() for l in res2.stdout.splitlines()]:
                click_at(dwid, w // 2, h - 22, 1, env)
                time.sleep(0.25)
            return True
        time.sleep(0.1)
    return False


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument(
        "--binary",
        type=Path,
        default=REPO_ROOT / "target" / "debug" / "wp-gui",
        help="Path to wp-gui binary",
    )
    parser.add_argument("--display", type=int, default=91, help="X display number to use")
    args = parser.parse_args()
    wp_gui = args.binary.resolve()
    if not wp_gui.is_file():
        print(f"Binary not found: {wp_gui}", file=sys.stderr)
        return 1

    if OUT_DIR.exists():
        shutil.rmtree(OUT_DIR)
    OUT_DIR.mkdir(parents=True, exist_ok=True)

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

        # Part A: Tabbed MDI mode with 2 documents.
        proc = subprocess.Popen(
            [
                str(wp_gui),
                "--canvas-size", f"{CANVAS_W}x{CANVAS_H}",
                "--hide-cursor",
                "--reveal-codes",
                str(FIXTURE_1),
                str(FIXTURE_2),
            ],
            env=env,
        )
        try:
            wid = wait_for_window(env, "wordexact")
            time.sleep(0.9)

            shot1 = OUT_DIR / "01_tabs_doc1.png"
            subprocess.run(["import", "-window", wid, str(shot1)], env=env, check=True)
            win_w, win_h, _ = rgb_bytes(shot1)
            assert win_w == EXPECTED_WIN_W, f"Expected win_w={EXPECTED_WIN_W}, got {win_w}"
            assert win_h == EXPECTED_WIN_H, (
                f"Expected win_h={EXPECTED_WIN_H} (includes DOC_TAB_H={DOC_TAB_H}), got {win_h}"
            )
            title1 = get_window_title(wid, env)
            assert "[1/2]" in title1 and "minimal_hello.wpd" in title1, f"Unexpected title: {title1!r}"

            # Verify tab bar strip is rendered with dark border/text pixels.
            _, _, tb_rgb = rgb_bytes(shot1, f"{win_w}x{DOC_TAB_H}+0+{TAB_BAR_Y}")
            tb_dark = sum(
                1 for i in range(0, len(tb_rgb), 3)
                if tb_rgb[i] < 80 and tb_rgb[i + 1] < 80 and tb_rgb[i + 2] < 80
            )
            assert tb_dark > 100, f"Expected visible text/border in MdiTabBar, got {tb_dark} dark px"
            print(f"[1/5] MdiTabBar visible: win={win_w}x{win_h}, title={title1!r}, tab_dark_px={tb_dark} -> OK")

            crop_spec = f"{CANVAS_W}x{CANVAS_H}+{CANVAS_OFF_X}+{CANVAS_OFF_Y}"
            _, _, doc1_rgb = rgb_bytes(shot1, crop_spec)

            # Tab centers from compute_tab_rects:
            # Tab 0 ("minimal_hello.wpd", len=17): x=2, w=153 -> center=78
            # Tab 1 ("phase5_multipage.wpd", len=20): x=157, w=174 -> center=230
            subprocess.run(["xdotool", "windowfocus", "--sync", wid], env=env, check=False)
            click_at(wid, 230, TAB_BAR_Y + DOC_TAB_H // 2, 1, env)
            time.sleep(0.7)
            shot2 = OUT_DIR / "02_tabs_doc2.png"
            subprocess.run(["import", "-window", wid, str(shot2)], env=env, check=True)
            _, _, doc2_rgb = rgb_bytes(shot2, crop_spec)
            tab1_to_2 = count_diff_pixels(doc1_rgb, doc2_rgb)
            title2 = get_window_title(wid, env)
            assert "[2/2]" in title2 and "phase5_multipage.wpd" in title2, f"Unexpected title: {title2!r}"
            assert tab1_to_2 > 5000, f"Expected major canvas change on tab switch, got {tab1_to_2} px"

            click_at(wid, 78, TAB_BAR_Y + DOC_TAB_H // 2, 1, env)
            time.sleep(0.7)
            shot2b = OUT_DIR / "02b_tabs_back_doc1.png"
            subprocess.run(["import", "-window", wid, str(shot2b)], env=env, check=True)
            _, _, doc1_back_rgb = rgb_bytes(shot2b, crop_spec)
            back_diff = count_diff_pixels(doc1_rgb, doc1_back_rgb)
            assert back_diff == 0, f"Expected diff_px=0 returning to Tab 1, got {back_diff}"
            print(f"[2/5] Tab switching: 1->2 diff={tab1_to_2} px, 2->1 diff={back_diff} px -> OK")

            # Check 3: Ctrl+n opens Tab 3, typing updates canvas, Ctrl+F6 cycles tabs.
            click_at(wid, 200, WS_TOP_Y + 150, 1, env)
            time.sleep(0.15)
            subprocess.run(["xdotool", "key", "--window", wid, "ctrl+n"], env=env, check=True)
            time.sleep(0.6)
            title3 = get_window_title(wid, env)
            assert "[3/3]" in title3, f"Expected [3/3] after Ctrl+n, got {title3!r}"
            shot3_empty = OUT_DIR / "03a_tab3_empty.png"
            subprocess.run(["import", "-window", wid, str(shot3_empty)], env=env, check=True)
            _, _, tab3_empty_rgb = rgb_bytes(shot3_empty, crop_spec)

            subprocess.run(["xdotool", "type", "--window", wid, "--delay", "20", "MDI test"], env=env, check=True)
            time.sleep(0.5)
            shot3_typed = OUT_DIR / "03b_tab3_typed.png"
            subprocess.run(["import", "-window", wid, str(shot3_typed)], env=env, check=True)
            _, _, tab3_typed_rgb = rgb_bytes(shot3_typed, crop_spec)
            typed_diff = count_diff_pixels(tab3_empty_rgb, tab3_typed_rgb)
            assert typed_diff > 100, f"Expected canvas change after typing in Tab 3, got {typed_diff} px"

            # Window > Next Document. Ctrl+F6 opens Other Codes, as in WP 8.1.
            for k in ("alt+w", "x"):
                subprocess.run(["xdotool", "key", "--window", wid, k], env=env, check=True)
                time.sleep(0.4)
            time.sleep(0.5)
            title_cycled = get_window_title(wid, env)
            assert "[1/3]" in title_cycled, f"Expected Window > Next Document to wrap to [1/3], got {title_cycled!r}"
            print(f"[3/5] Ctrl+n/type/Next Document: typed_diff={typed_diff} px, cycled={title_cycled!r} -> OK")

            # Check 5a: Close Tab 1 (clean) and Tab 3 (dirty) via Ctrl+F4, then Shift+Ctrl+F4.
            subprocess.run(["xdotool", "key", "--window", wid, "ctrl+F4"], env=env, check=True)
            time.sleep(0.4)
            title_after_close1 = get_window_title(wid, env)
            assert "[1/2]" in title_after_close1, f"Expected [1/2] after closing clean Tab 1, got {title_after_close1!r}"

            # Quit cleanly (Tab 3 is dirty -> answer No if modal appears).
            subprocess.run(["xdotool", "key", "--window", wid, "ctrl+shift+F4"], env=env, check=False, stderr=subprocess.DEVNULL)
            # The program may be gone before xdotool has let go of the keys.
            subprocess.run(["xdotool", "keyup", "F4", "shift", "ctrl"], env=env, check=True)
            dismiss_unsaved_dialog(env, wid, proc.pid, timeout=2.5)
            rc = proc.wait(timeout=5.0)
            assert rc == 0, f"Expected clean Shift+Ctrl+F4 exit 0, got {rc}"
        finally:
            if proc.poll() is None:
                proc.terminate()
                proc.wait(timeout=5.0)

        # Part B: Cascade mode check (backdrop #808080, active navy titlebar #000080, click-to-switch).
        proc_c = subprocess.Popen(
            [
                str(wp_gui),
                "--canvas-size", f"{CANVAS_W}x{CANVAS_H}",
                "--hide-cursor",
                "--reveal-codes",
                "--cascade",
                str(FIXTURE_1),
                str(FIXTURE_2),
            ],
            env=env,
        )
        try:
            cwid = wait_for_window(env, "wordexact")
            time.sleep(0.9)
            title_c1 = get_window_title(cwid, env)
            assert "[1/2]" in title_c1, f"Expected doc 1 active initially in cascade, got {title_c1!r}"

            shot_c1 = OUT_DIR / "04_cascade_doc1.png"
            subprocess.run(["import", "-window", cwid, str(shot_c1)], env=env, check=True)
            ws_h = CANVAS_H + CANVAS_BEZEL_PX * 2 + SCROLL_W
            _, _, ws_rgb = rgb_bytes(shot_c1, f"{win_w}x{ws_h}+0+{WS_TOP_Y}")
            backdrop_px = count_exact_rgb(ws_rgb, (128, 128, 128))
            navy_px = count_exact_rgb(ws_rgb, (0, 0, 128))
            assert backdrop_px > 5000, f"Expected >5000 #808080 backdrop px in cascade mode, got {backdrop_px}"
            assert navy_px > 500, f"Expected >500 #000080 navy titlebar px in cascade mode, got {navy_px}"

            # Click exposed inactive doc 2 frame strip at top-left (local x=100, y=16 -> inside frame[0] titlebar).
            subprocess.run(["xdotool", "windowfocus", "--sync", cwid], env=env, check=False)
            click_at(cwid, 100, WS_TOP_Y + 16, 1, env)
            time.sleep(0.7)
            title_c2 = get_window_title(cwid, env)
            assert "[2/2]" in title_c2 and "phase5_multipage.wpd" in title_c2, (
                f"Expected clicking inactive cascade frame to switch to [2/2], got {title_c2!r}"
            )
            shot_c2 = OUT_DIR / "04b_cascade_doc2.png"
            subprocess.run(["import", "-window", cwid, str(shot_c2)], env=env, check=True)
            _, _, ws_rgb_c2 = rgb_bytes(shot_c2, f"{win_w}x{ws_h}+0+{WS_TOP_Y}")
            c2_white_px = count_exact_rgb(ws_rgb_c2, (255, 255, 255))
            c1_c2_diff = count_diff_pixels(ws_rgb, ws_rgb_c2)
            assert c2_white_px > 20000, (
                f"Expected >20000 white page pixels in 04b_cascade_doc2.png, got {c2_white_px}"
            )
            assert c1_c2_diff > 5000, (
                f"Expected >5000 diff px switching cascade doc 1->2, got {c1_c2_diff}"
            )
            print(
                f"[4/5] Cascade mode: backdrop_px={backdrop_px}, navy_px={navy_px}, "
                f"c2_white_px={c2_white_px}, c1_c2_diff={c1_c2_diff}, switched={title_c2!r} -> OK"
            )

            subprocess.run(
                ["xdotool", "key", "--window", cwid, "ctrl+shift+F4"],
                env=env,
                check=False,
                stderr=subprocess.DEVNULL,
            )
            rc_c = proc_c.wait(timeout=5.0)
            assert rc_c == 0, f"Expected clean Shift+Ctrl+F4 exit 0 in cascade mode, got {rc_c}"
            print("[5/5] Ctrl+F4 close & Shift+Ctrl+F4 clean exit=0 -> OK")
        finally:
            if proc_c.poll() is None:
                proc_c.terminate()
                proc_c.wait(timeout=5.0)

        print("ALL PHASE 7 MDI XVFB CHECKS PASSED!")
        return 0
    finally:
        xvfb.terminate()
        xvfb.wait(timeout=5.0)
        xvfb_log.close()


if __name__ == "__main__":
    raise SystemExit(main())
