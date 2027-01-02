#!/usr/bin/env python3
"""Phase 6 live Xvfb GUI verification for wp-gui.

Verifies the authentic WP 8.1 Motif desktop shell:
1. Bit-exact fl_draw_image() blit parity with Toolbar + Property Bar + Ruler Bar enabled
2. Colorful 16-color clean-room Motif pixel-art icons in the Toolbar
3. Property Bar controls and Ruler Bar white printable track + tick marks
4. Vertical scrollbar Next/Previous Page jump buttons (Page 1 -> Page 2 -> Page 1)
5. Alt+Shift+F3 Ruler Bar collapse and restore
6. 10-icon illustrated Preferences Hub modal dialog
7. Right-click Document QuickMenu popup and clean Shift+Ctrl+F4 exit

All screenshots and scratch files live strictly inside gitignored reference/phase6_verify/.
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
OUT_DIR = REPO_ROOT / "reference" / "phase6_verify"
WP_GUI = REPO_ROOT / "target" / "debug" / "wp-gui"
FIXTURE_WPD = REPO_ROOT / "tests" / "fixtures" / "phase5_m3_export_layout.wpd"

# Must match crates/wp-gui/src/main.rs, ruler.rs, and canvas.rs.
MENU_H = 26
TOOLBAR_H = 30
PROPBAR_H = 28
RULER_H = 46
CANVAS_BEZEL_PX = 2
CANVAS_W = 850
CANVAS_H = 568
SCROLL_W = 16
WIN_W = CANVAS_W + CANVAS_BEZEL_PX * 2 + SCROLL_W

CANVAS_OFF_X = CANVAS_BEZEL_PX
CANVAS_OFF_Y = MENU_H + TOOLBAR_H + PROPBAR_H + RULER_H + CANVAS_BEZEL_PX

# Toolbar btn_prefs center computed from main.rs layout:
# tx: 4 + 26*8 + 28 + 6 + 26*3 + 28 + 6 + 26 + 28 + 6 + 26 + 28 + 18 + 26*2 = 614 (width 24 -> center 626); the sum is that of main.rs
PREFS_BTN_X = 626
PREFS_BTN_Y = MENU_H + TOOLBAR_H // 2

# Scrollbar page-jump button centers (inside mid_row starting at y=108, h=572 -> bottom 680).
MID_TOP = MENU_H + TOOLBAR_H + PROPBAR_H + RULER_H
MID_BOT = MID_TOP + CANVAS_H + CANVAS_BEZEL_PX * 2
PAGE_BTN_X = CANVAS_W + CANVAS_BEZEL_PX * 2 + SCROLL_W // 2
NEXT_PAGE_Y = MID_BOT - SCROLL_W // 2
PREV_PAGE_Y = MID_BOT - SCROLL_W - SCROLL_W // 2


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


def distinct_non_grey_colors(rgb: bytes) -> set[tuple[int, int, int]]:
    colors: set[tuple[int, int, int]] = set()
    for i in range(0, len(rgb), 3):
        r, g, b = rgb[i], rgb[i + 1], rgb[i + 2]
        if max(r, g, b) - min(r, g, b) >= 24:
            colors.add((r, g, b))
    return colors


def count_color(rgb: bytes, predicate) -> int:
    n = 0
    for i in range(0, len(rgb), 3):
        if predicate(rgb[i], rgb[i + 1], rgb[i + 2]):
            n += 1
    return n


def no_proofreading() -> Path:
    """Preferences without the marks of the proofreader, which a plain rendering does not have."""
    ini = OUT_DIR / "no_marks.ini"
    ini.write_text("[proofing]\nspell_as_you_go = false\ngrammar_as_you_go = false\n")
    return ini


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


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--display", type=int, default=90, help="X display number to use")
    args = parser.parse_args()

    if not WP_GUI.is_file():
        print("Build wp-gui first: cargo build -p wp-gui", file=sys.stderr)
        return 1

    if OUT_DIR.exists():
        shutil.rmtree(OUT_DIR)
    OUT_DIR.mkdir(parents=True, exist_ok=True)

    # Headless reference dump for bit-exact fl_draw_image() parity check.
    dump_png = OUT_DIR / "dump_expected.png"
    dump_out = subprocess.check_output(
        [
            str(WP_GUI),
            "--canvas-size", f"{CANVAS_W}x{CANVAS_H}",
            "--reveal-codes",
            "--hide-cursor",
            "--dump-canvas", str(dump_png),
            str(FIXTURE_WPD),
        ],
        text=True,
    ).strip()
    dump_meta = json.loads(dump_out)
    assert dump_meta["ok"] is True
    _, _, exp_rgb = rgb_bytes(dump_png)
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

        proc = subprocess.Popen(
            [
                str(WP_GUI),
                "--prefs", str(no_proofreading()),
                "--canvas-size", f"{CANVAS_W}x{CANVAS_H}",
                "--reveal-codes",
                "--hide-cursor",
                "--ruler",
                str(FIXTURE_WPD),
            ],
            env=env,
        )
        try:
            wid = wait_for_window(env, "wordexact")
            time.sleep(0.9)

            # Check 1: blit parity + Toolbar/Property Bar/Ruler Bar visual checks.
            shot1 = OUT_DIR / "01_main_with_ruler.png"
            subprocess.run(["import", "-window", wid, str(shot1)], env=env, check=True)
            crop_spec = f"{CANVAS_W}x{CANVAS_H}+{CANVAS_OFF_X}+{CANVAS_OFF_Y}"
            _, _, live_rgb = rgb_bytes(shot1, crop_spec)
            diff_px = count_diff_pixels(live_rgb, exp_rgb)
            if diff_px != 0:
                crop_png = OUT_DIR / "01_canvas_crop.png"
                diff_png = OUT_DIR / "01_blit_diff.png"
                subprocess.run(["convert", str(shot1), "-crop", crop_spec, "+repage", str(crop_png)], check=True)
                subprocess.run(["compare", str(crop_png), str(dump_png), str(diff_png)], check=False)
                raise AssertionError(f"Expected 0 differing blit pixels, got {diff_px} (see {diff_png})")

            _, _, tb_rgb = rgb_bytes(shot1, f"{WIN_W}x{TOOLBAR_H}+0+{MENU_H}")
            tb_colors = distinct_non_grey_colors(tb_rgb)
            assert len(tb_colors) >= 8, f"Expected >=8 distinct non-grey icon colors in Toolbar, got {len(tb_colors)}"

            _, _, pb_rgb = rgb_bytes(shot1, f"{WIN_W}x{PROPBAR_H}+0+{MENU_H + TOOLBAR_H}")
            pb_white = count_color(pb_rgb, lambda r, g, b: r > 245 and g > 245 and b > 245)
            pb_dark = count_color(pb_rgb, lambda r, g, b: r < 60 and g < 60 and b < 60)
            assert pb_white > 3000, f"Expected white Choice boxes in Property Bar, got {pb_white} white px"
            assert pb_dark > 200, f"Expected dark icons/labels in Property Bar, got {pb_dark} dark px"

            _, _, ruler_rgb = rgb_bytes(shot1, f"{WIN_W}x{RULER_H}+0+{MENU_H + TOOLBAR_H + PROPBAR_H}")
            ruler_white = count_color(ruler_rgb, lambda r, g, b: r > 245 and g > 245 and b > 245)
            ruler_dark = count_color(ruler_rgb, lambda r, g, b: r < 80 and g < 80 and b < 80)
            assert ruler_white > 5000, f"Expected white printable track in Ruler Bar, got {ruler_white} white px"
            assert ruler_dark > 200, f"Expected tick/margin marks in Ruler Bar, got {ruler_dark} dark px"
            # Regression check: icon-only buttons stay centered inside bevels (no icon bleed on top 2 px bevel rows).
            _, _, save_top_rgb = rgb_bytes(shot1, f"20x2+58+{MENU_H + 3}")
            save_top_dark = count_color(save_top_rgb, lambda r, g, b: r < 120 and g < 120 and b < 120)
            assert save_top_dark == 0, f"Expected 0 dark icon px on Toolbar Save top bevel, got {save_top_dark}"

            _, _, bold_top_rgb = rgb_bytes(shot1, f"20x2+254+{MENU_H + TOOLBAR_H + 3}")
            bold_top_dark = count_color(bold_top_rgb, lambda r, g, b: r < 120 and g < 120 and b < 120)
            assert bold_top_dark == 0, f"Expected 0 dark icon px on Property Bar Bold top bevel, got {bold_top_dark}"

            print(
                f"[2/5] Blit parity & bars: diff_px=0, toolbar_colors={len(tb_colors)}, "
                f"propbar_white={pb_white}, ruler_white={ruler_white}, ruler_dark={ruler_dark}, "
                f"bevel_dark=(0,0) -> OK"
            )

            # Check 2: Vertical scrollbar Next Page (▼) and Previous Page (▲) jump buttons.
            subprocess.run(["xdotool", "windowfocus", "--sync", wid], env=env, check=False)
            click_at(wid, PAGE_BTN_X, NEXT_PAGE_Y, 1, env)
            time.sleep(1.0)
            shot2 = OUT_DIR / "02_page2_jump.png"
            subprocess.run(["import", "-window", wid, str(shot2)], env=env, check=True)
            _, _, p2_rgb = rgb_bytes(shot2, crop_spec)
            p1_p2_diff = count_diff_pixels(live_rgb, p2_rgb)
            assert p1_p2_diff > 10000, f"Expected major canvas change on Next Page jump, got {p1_p2_diff} px"

            click_at(wid, PAGE_BTN_X, PREV_PAGE_Y, 1, env)
            time.sleep(1.0)
            shot2b = OUT_DIR / "02b_back_to_page1.png"
            subprocess.run(["import", "-window", wid, str(shot2b)], env=env, check=True)
            _, _, back_rgb = rgb_bytes(shot2b, crop_spec)
            back_diff = count_diff_pixels(live_rgb, back_rgb)
            assert back_diff < 500, f"Expected return to Page 1 after Prev Page jump, got {back_diff} diff px"
            print(f"[3/5] Scrollbar page jump: p1->p2 diff={p1_p2_diff} px, p2->p1 diff={back_diff} px -> OK")

            # Check 3: Alt+Shift+F3 Ruler Bar toggle off and back on.
            click_at(wid, 200, 260, 1, env)
            time.sleep(0.3)
            subprocess.run(["xdotool", "key", "--window", wid, "alt+shift+F3"], env=env, check=True)
            time.sleep(0.7)
            shot3 = OUT_DIR / "03_ruler_off.png"
            subprocess.run(["import", "-window", wid, str(shot3)], env=env, check=True)
            _, _, ruler_off_rgb = rgb_bytes(shot3, f"{WIN_W}x{RULER_H}+0+{MENU_H + TOOLBAR_H + PROPBAR_H}")
            ruler_toggle_diff = count_diff_pixels(ruler_rgb, ruler_off_rgb)
            assert ruler_toggle_diff > 5000, f"Expected Ruler Bar band to collapse on Alt+Shift+F3, got {ruler_toggle_diff} px"
            subprocess.run(["xdotool", "key", "--window", wid, "alt+shift+F3"], env=env, check=True)
            time.sleep(0.7)

            # Check 4: Click Preferences icon in Toolbar -> capture 10-icon Preferences Hub modal.
            click_at(wid, PREFS_BTN_X, PREFS_BTN_Y, 1, env)
            pwid = wait_for_window(env, "^Preferences$", timeout=6.0)
            time.sleep(0.5)
            shot4 = OUT_DIR / "04_prefs_hub.png"
            subprocess.run(["import", "-window", pwid, str(shot4)], env=env, check=True)
            _, _, pref_rgb = rgb_bytes(shot4)
            pref_colors = distinct_non_grey_colors(pref_rgb)
            assert len(pref_colors) >= 8, f"Expected >=8 distinct non-grey icon colors in Preferences Hub, got {len(pref_colors)}"
            subprocess.run(["xdotool", "windowfocus", "--sync", pwid], env=env, check=False)
            subprocess.run(["xdotool", "key", "Escape"], env=env, check=True)
            time.sleep(0.4)
            still_open = subprocess.run(
                ["xdotool", "search", "--name", "^Preferences$"],
                env=env,
                capture_output=True,
                text=True,
            )
            assert not still_open.stdout.strip(), f"Expected Preferences dialog to close on Escape, still open: {still_open.stdout}"
            print(f"[4/5] Ruler toggle diff={ruler_toggle_diff} px, Preferences Hub colors={len(pref_colors)} -> OK")

            # Check 5: Right-click Document QuickMenu popup & clean Shift+Ctrl+F4 exit.
            subprocess.run(["xdotool", "windowfocus", "--sync", wid], env=env, check=False)
            pre_menu = OUT_DIR / "05_pre_menu.png"
            subprocess.run(["import", "-window", "root", str(pre_menu)], env=env, check=True)
            _, _, pre_menu_rgb = rgb_bytes(pre_menu)
            click_at(wid, 200, 260, 3, env)
            time.sleep(0.5)
            shot5 = OUT_DIR / "05_context_menu.png"
            subprocess.run(["import", "-window", "root", str(shot5)], env=env, check=True)
            _, _, menu_rgb = rgb_bytes(shot5)
            menu_diff = count_diff_pixels(pre_menu_rgb, menu_rgb)
            assert menu_diff > 1000, f"Expected QuickMenu popup pixels on right-click, got {menu_diff} diff px"
            subprocess.run(["xdotool", "key", "Escape"], env=env, check=True)
            time.sleep(0.3)

            subprocess.run(["xdotool", "key", "--window", wid, "ctrl+shift+F4"], env=env, check=False, stderr=subprocess.DEVNULL)
            rc = proc.wait(timeout=5)
            assert rc == 0, f"Expected clean exit 0 after Shift+Ctrl+F4, got {rc}"
            print(f"[5/5] QuickMenu popup captured (diff={menu_diff} px) & dismissed, Shift+Ctrl+F4 clean exit=0 -> OK")
        finally:
            if proc.poll() is None:
                proc.kill()
                proc.wait(timeout=5)
    finally:
        xvfb.send_signal(signal.SIGTERM)
        try:
            xvfb.wait(timeout=5)
        except subprocess.TimeoutExpired:
            xvfb.kill()
        xvfb_log.close()

    print("ALL PHASE 6 XVFB CHECKS PASSED!")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
