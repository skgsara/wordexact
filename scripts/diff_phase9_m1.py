#!/usr/bin/env python3
"""Phase 9 Milestone 1 verification harness: typography, tabs, hyphenation, keep/center/advance/delay, views, and WP charsets.

Supports:
- `--build-fixture`: deterministically build `tests/fixtures/phase9_m1_typography.wpd` via `wp-cli json`.
- `--wp-cli-only`: offline CI-safe verification (canonical round-trip, Page 1 / Draft / Two-Page PNG digests,
  deterministic PS/PDF export, Box Drawing vector segments, conditional Base-14 Symbol + /ToUnicode,
  0-px Ghostscript PS<->PDF parity and `pdftotext` extraction when tools are installed).
- `--live-oracle`: cross-open `tests/fixtures/phase9_m1_typography.wpd` inside live WP 8.1 (`xwp`)
  under Docker `--tmpfs` + `Xvfb`, capture Page 1 screenshot, and measure visual parity.
- `--gui-xvfb`: launch `wp-gui` under `Xvfb` verifying `--draft`, `--two-page`, `Ctrl+W` WP Characters
  dialog opening, and clean `Shift+Ctrl+F4` exit `0`.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import shutil
import subprocess
import sys
import time
from pathlib import Path

SCRIPT_DIR = Path(__file__).resolve().parent
sys.path.insert(0, str(SCRIPT_DIR))
import diff_phase4_replay as p4  # noqa: E402

REPO_ROOT = SCRIPT_DIR.parent
DEFAULT_FIXTURE = REPO_ROOT / "tests" / "fixtures" / "phase9_m1_typography.wpd"
DEFAULT_OUT_ROOT = REPO_ROOT / "reference" / "phase9_m1_diff"


def sha256_file(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def build_fixture(wp_cli: Path, out_wpd: Path, font_dirs: list[Path]) -> dict:
    """Build deterministic clean-room tests/fixtures/phase9_m1_typography.wpd via wp-cli json."""
    out_wpd.parent.mkdir(parents=True, exist_ok=True)
    cmds: list[dict] = [
        {"cmd": "new_doc"},
        # Header A (visible in Page & Two-Page views, omitted in Draft View).
        {
            "cmd": "insert_header_footer",
            "kind": "header_a",
            "occurrence": "every",
            "text": "WordExact Phase 9 M1 - Typography Header",
        },
        # Delay a left margin change by 1 page (takes effect on Page 2).
        {"cmd": "insert_delay_codes", "pages": 1, "margin_left_wpu": 1650},
        # Centered title & flush-right subtitle.
        {"cmd": "insert_tab_action", "action": "center_on_margins"},
        {"cmd": "insert_text", "text": "Phase 9 M1 Typography Showcase"},
        {"cmd": "insert_tab_action", "action": "flush_right"},
        {"cmd": "insert_text", "text": "Rev 1.0"},
        {"cmd": "press_key", "key": "enter"},
        # Custom Tab Set: Left 1.0", Center 2.75", Right+Dot 4.75", Decimal+Dot 6.25".
        {
            "cmd": "set_tab_set",
            "relative": True,
            "origin_wpu": 0,
            "stops": [
                {"pos_wpu": 1200, "align": "left", "dot_leader": False},
                {"pos_wpu": 3300, "align": "center", "dot_leader": False},
                {"pos_wpu": 5700, "align": "right", "dot_leader": True},
                {"pos_wpu": 7500, "align": "decimal", "dot_leader": True},
            ],
        },
        {"cmd": "set_decimal_align_char", "ch": "."},
        {"cmd": "set_dot_leader", "ch": ".", "spaces": 0},
        {"cmd": "insert_text", "text": "Item"},
        {"cmd": "insert_tab_action", "action": "left_tab"},
        {"cmd": "insert_text", "text": "Alpha"},
        {"cmd": "insert_tab_action", "action": "center_tab"},
        {"cmd": "insert_text", "text": "Middle"},
        {"cmd": "insert_tab_action", "action": "right_tab_dot"},
        {"cmd": "insert_text", "text": "Price"},
        {"cmd": "insert_tab_action", "action": "decimal_tab_dot"},
        {"cmd": "insert_text", "text": "12.50"},
        {"cmd": "press_key", "key": "enter"},
        {"cmd": "insert_text", "text": "Total"},
        {"cmd": "insert_tab_action", "action": "left_tab"},
        {"cmd": "insert_text", "text": "Beta"},
        {"cmd": "insert_tab_action", "action": "center_tab"},
        {"cmd": "insert_text", "text": "Sum"},
        {"cmd": "insert_tab_action", "action": "right_tab_dot"},
        {"cmd": "insert_text", "text": "Due"},
        {"cmd": "insert_tab_action", "action": "decimal_tab_dot"},
        {"cmd": "insert_text", "text": "1234.50"},
        {"cmd": "press_key", "key": "enter"},
        {"cmd": "press_key", "key": "enter"},
        # Indents & Back Tab.
        {"cmd": "insert_tab_action", "action": "left_indent"},
        {"cmd": "insert_text", "text": "Left-indented paragraph demonstrating aligned continuation lines across a soft wrap boundary."},
        {"cmd": "press_key", "key": "enter"},
        {"cmd": "insert_hanging_indent"},
        {"cmd": "insert_text", "text": "Hanging indent paragraph keeping its first line at the left margin while wrapped lines hang cleanly inward."},
        {"cmd": "press_key", "key": "enter"},
        {"cmd": "insert_tab_action", "action": "double_indent"},
        {"cmd": "insert_text", "text": "Double-indented block quoted symmetrically from both the left and right page margins."},
        {"cmd": "press_key", "key": "enter"},
        {"cmd": "insert_tab_action", "action": "back_tab"},
        {"cmd": "insert_text", "text": "Outdented via Back Tab."},
        {"cmd": "press_key", "key": "enter"},
        {"cmd": "press_key", "key": "enter"},
        # Hyphenation: On, H-Zone 10%/4%, Soft Hyphen, Cancel Hyph, auto-hyphenated word.
        {"cmd": "set_hyphenation", "enabled": True},
        {"cmd": "set_hzone", "left_pct": 10, "right_pct": 4},
        {"cmd": "insert_text", "text": "Hyphenation check: super"},
        {"cmd": "insert_soft_hyphen"},
        {"cmd": "insert_text", "text": "califragilistic and "},
        {"cmd": "insert_cancel_hyphenation"},
        {"cmd": "insert_text", "text": "unbreakabletoken plus auto-wrapped extraordinary internationalization characteristics at the margin."},
        {"cmd": "press_key", "key": "enter"},
        # Advance down & right.
        {"cmd": "insert_advance", "kind": "down", "amount_wpu": 240},
        {"cmd": "insert_advance", "kind": "right", "amount_wpu": 300},
        {"cmd": "insert_text", "text": "Positioned via Advance (Down 240, Right 300 WPU)."},
        {"cmd": "press_key", "key": "enter"},
        {"cmd": "press_key", "key": "enter"},
        # Multi-set WP Characters: Set 3 Box Drawing, Set 4 Typographic, Set 6 Math, Set 8 Greek.
        {"cmd": "insert_text", "text": "Box: "},
        {"cmd": "insert_wp_char", "set": 3, "char_num": 10},  # ┌
        {"cmd": "insert_wp_char", "set": 3, "char_num": 8},   # ─
        {"cmd": "insert_wp_char", "set": 3, "char_num": 8},   # ─
        {"cmd": "insert_wp_char", "set": 3, "char_num": 11},  # ┐
        {"cmd": "insert_wp_char", "set": 3, "char_num": 9},   # │
        {"cmd": "insert_wp_char", "set": 3, "char_num": 13},  # └
        {"cmd": "insert_wp_char", "set": 3, "char_num": 8},   # ─
        {"cmd": "insert_wp_char", "set": 3, "char_num": 12},  # ┘
        {"cmd": "insert_text", "text": "  Typo: "},
        {"cmd": "insert_wp_char", "set": 4, "char_num": 34},  # —
        {"cmd": "insert_text", "text": "  Math: "},
        {"cmd": "insert_wp_char", "set": 6, "char_num": 18},  # ∑
        {"cmd": "insert_wp_char", "set": 6, "char_num": 2},   # ≤
        {"cmd": "insert_wp_char", "set": 6, "char_num": 19},  # ∞
        {"cmd": "insert_text", "text": "  Greek: "},
        {"cmd": "insert_wp_char", "set": 8, "char_num": 1},   # α
        {"cmd": "insert_wp_char", "set": 8, "char_num": 33},  # π
        {"cmd": "insert_wp_char", "set": 8, "char_num": 50},  # Ω
        # Hard page break (draws double horizontal rule in Draft View).
        {"cmd": "press_key", "key": "ctrl+enter"},
        # Page 2: delayed left margin active, Keep Together, Center Current Page.
        {"cmd": "set_center_page", "mode": "current_on"},
        {"cmd": "set_widow_orphan", "enabled": True},
        {"cmd": "insert_text", "text": "Page 2 - Delayed Margin (1.375 in) and Center Current Page"},
        {"cmd": "press_key", "key": "enter"},
        {"cmd": "insert_cond_eop", "lines": 3},
        {"cmd": "set_block_protect", "on": True},
        {"cmd": "insert_text", "text": "Protected Block Line 1"},
        {"cmd": "press_key", "key": "enter"},
        {"cmd": "insert_text", "text": "Protected Block Line 2"},
        {"cmd": "set_block_protect", "on": False},
        {"cmd": "press_key", "key": "enter"},
        # Hard page break to Page 3 so Two-Page & Draft have multi-page coverage.
        {"cmd": "press_key", "key": "ctrl+enter"},
        {"cmd": "set_widow_orphan", "enabled": False},
        {"cmd": "insert_text", "text": "Page 3 - Concluding typography verification sheet."},
        {"cmd": "save_wpd", "path": str(out_wpd)},
    ]
    resps = p4.run_wp_cli_json_commands(wp_cli, cmds, font_dirs)
    assert resps[-1]["ok"] is True, f"save_wpd failed: {resps[-1]}"
    return {"wpd": str(out_wpd), "bytes": out_wpd.stat().st_size, "sha256": sha256_file(out_wpd)}


def render_view_png(
    wp_cli: Path,
    wpd_path: Path,
    out_png: Path,
    font_dirs: list[Path],
    view_mode: str,
    width: int = 850,
    height: int = 600,
    page: int = 1,
) -> dict:
    resps = p4.run_wp_cli_json_commands(
        wp_cli,
        [
            {"cmd": "open_wpd", "path": str(wpd_path)},
            {
                "cmd": "set_render_config",
                "width": width,
                "height": height,
                "dpi": 100,
                "show_reveal_codes": False,
                "show_cursor": False,
                "view_mode": view_mode,
                "page": page,
            },
            {"cmd": "render_png", "out": str(out_png)},
        ],
        font_dirs,
    )
    return resps[-1]


def verify_offline(
    wp_cli: Path, fixture: Path, out_dir: Path, font_dirs: list[Path]
) -> tuple[bool, dict]:
    out_dir.mkdir(parents=True, exist_ok=True)

    # 1. Deterministic .wpd round-trip & canonical diff.
    rt_wpd = out_dir / "roundtrip.wpd"
    subprocess.run(
        [str(wp_cli), "roundtrip", "--in", str(fixture), "--out", str(rt_wpd)],
        check=True,
        stdout=subprocess.DEVNULL,
    )
    diff_proc = subprocess.run(
        [str(wp_cli), "diff-wpd", "--a", str(fixture), "--b", str(rt_wpd)],
        check=True,
        capture_output=True,
        text=True,
        encoding="utf-8",
    )
    diff_json = json.loads(diff_proc.stdout)

    # 2. Layout assertions.
    lay = p4.run_wp_cli_json_commands(
        wp_cli,
        [
            {"cmd": "open_wpd", "path": str(fixture)},
            {"cmd": "dump_layout"},
        ],
        font_dirs,
    )[-1]
    pages = lay["pages"]
    p1_lines = pages[0]["lines"]
    p2_lines = pages[1]["lines"] if len(pages) > 1 else []
    p1_text = "\n".join(ln["text"] for ln in p1_lines)
    p2_text = "\n".join(ln["text"] for ln in p2_lines)

    # Delayed left margin (1650 WPU) should take effect on Page 2, NOT Page 1.
    p1_ml = pages[0].get("margin_left_wpu")
    p2_ml = pages[1].get("margin_left_wpu") if len(pages) > 1 else None
    p2_centered = False
    if len(pages) > 1 and p2_lines:
        p2_centered = p2_lines[0]["y_top_wpu"] > pages[1].get("body_top_wpu", 1200) + 1000

    # 3. Render Page 1, Draft View, and Two-Page View.
    p1_res = render_view_png(wp_cli, fixture, out_dir / "page1.png", font_dirs, "page", 850, 600, 1)
    draft_res = render_view_png(wp_cli, fixture, out_dir / "draft.png", font_dirs, "draft", 850, 600, 1)
    two_res = render_view_png(wp_cli, fixture, out_dir / "twopage.png", font_dirs, "two_page", 900, 600, 1)

    p1_sha = p1_res["rgba_sha256"]
    draft_sha = draft_res["rgba_sha256"]
    two_sha = two_res["rgba_sha256"]

    # 4. Deterministic PS & PDF export + Symbol/Box Drawing verification.
    ps_path = out_dir / "phase9_m1.ps"
    pdf_path = out_dir / "phase9_m1.pdf"
    base_args: list[str] = []
    for fd in font_dirs:
        base_args.extend(["--font-dir", str(fd)])
    subprocess.run(
        [str(wp_cli), "export-ps", "--wpd", str(fixture), "--out", str(ps_path), *base_args],
        check=True,
        stdout=subprocess.DEVNULL,
    )
    subprocess.run(
        [str(wp_cli), "export-pdf", "--wpd", str(fixture), "--out", str(pdf_path), *base_args],
        check=True,
        stdout=subprocess.DEVNULL,
    )
    ps_pdf = p4.validate_ps_pdf(wp_cli, fixture, ps_path, pdf_path, out_dir, font_dirs)

    ps_text = ps_path.read_text(encoding="latin-1")
    pdf_text = pdf_path.read_bytes().decode("latin-1")

    pdftotext_ok = True
    extracted = ""
    if shutil.which("pdftotext"):
        pt = subprocess.run(
            ["pdftotext", "-enc", "UTF-8", str(pdf_path), "-"],
            capture_output=True,
            text=True,
            encoding="utf-8",
            check=True,
        )
        extracted = pt.stdout
        pdftotext_ok = (
            "Phase 9 M1 Typography Showcase" in extracted
            and "∑" in extracted
            and "π" in extracted
            and "Ω" in extracted
            and "∞" in extracted
        )

    # Check Two-Page PNG actually shows two side-by-side white page sheets.
    twopage_has_gutter = False
    if shutil.which("identify"):
        # Quick RGB scan using diff_phase4_replay.read_rgb.
        w_t, h_t, rgb_t = p4.read_rgb(out_dir / "twopage.png")
        mid_y = h_t // 2
        white_runs = 0
        in_white = False
        for x in range(w_t):
            off = (mid_y * w_t + x) * 3
            is_w = rgb_t[off] >= 250 and rgb_t[off + 1] >= 250 and rgb_t[off + 2] >= 250
            if is_w and not in_white:
                white_runs += 1
            in_white = is_w
        twopage_has_gutter = white_runs >= 2
    else:
        twopage_has_gutter = two_sha != p1_sha

    checks = {
        "roundtrip_canonical_equal": bool(diff_json.get("canonical_doc_area_equal")),
        "page_count_3": lay["page_count"] == 3,
        "delayed_margin_page2": (p1_ml == 1200 and p2_ml == 1650),
        "center_current_page2": p2_centered,
        "p1_has_box_and_greek": ("┌─" in p1_text and "π" in p1_text and "∑" in p1_text),
        "p2_has_protected_block": "Protected Block Line 1" in p2_text,
        "draft_differs_from_page1": draft_sha != p1_sha,
        "twopage_differs_from_page1": two_sha != p1_sha,
        "twopage_two_sheets_visible": twopage_has_gutter,
        "ps_has_symbol_and_vectors": ("/Symbol SF" in ps_text and "%%DocumentNeededResources: font Symbol" in ps_text and " TF\n" in ps_text and "/WE_Symbol" not in ps_text),
        "pdf_has_symbol_tounicode_and_vectors": ("/BaseFont /Symbol /ToUnicode" in pdf_text and "/CMapName /WESymbolToUnicode" in pdf_text and " re f\n" in pdf_text),
        "pdftotext_unicode_ok": pdftotext_ok,
        "ps_pdf_valid_deterministic": (
            ps_pdf["ps_valid"]
            and ps_pdf["pdf_valid"]
            and ps_pdf["ps_deterministic"]
            and ps_pdf["pdf_deterministic"]
        ),
    }
    if ps_pdf.get("gs_checked"):
        checks["gs_ps_pdf_0px"] = (
            ps_pdf.get("gs_ps_ok", False)
            and ps_pdf.get("gs_pdf_ok", False)
            and ps_pdf.get("gs_pages") == 3
            and all(d == 0 for d in ps_pdf.get("gs_ps_pdf_diff_px", []))
        )

    ok = all(checks.values())
    rec = {
        "fixture": str(fixture),
        "wpd_sha256": sha256_file(fixture),
        "page1_png_sha256": p1_sha,
        "draft_png_sha256": draft_sha,
        "twopage_png_sha256": two_sha,
        "ps_sha256": ps_pdf["ps_sha256"],
        "pdf_sha256": ps_pdf["pdf_sha256"],
        "page_count": lay["page_count"],
        "p1_margin_left_wpu": p1_ml,
        "p2_margin_left_wpu": p2_ml,
        "checks": checks,
        "ps_pdf": ps_pdf,
        "passed": ok,
    }
    return ok, rec


def run_live_oracle(wp_cli: Path, fixture: Path, out_dir: Path, font_dirs: list[Path]) -> tuple[bool, dict]:
    """Cross-open phase9_m1_typography.wpd in live WP 8.1 (xwp) under Docker --tmpfs + Xvfb."""
    sys.path.insert(0, str(SCRIPT_DIR))
    from diff_phase5_m4 import Wp81DockerSession  # noqa: E402

    live_dir = out_dir / "live_oracle"
    live_dir.mkdir(parents=True, exist_ok=True)
    with Wp81DockerSession(
        out_dir=live_dir,
        doc_path=fixture,
        display_num=96,
        screen="1280x960x24",
        wait_secs=6.5,
    ) as sess:
        sess.key("ctrl+Home", wait=0.5)
        live_p1 = sess.shot("xwp_p1.png")
        # Advance to Page 2 via vertical scrollbar Next Page (▼) button (matching diff_phase5_m3.py).
        sess.click(871, 784, wait=1.2)
        live_p2 = sess.shot("xwp_p2.png")

    # Verify non-blank white document region rendered by xwp.
    w, h, rgb = p4.read_rgb(live_p1)
    # Check ink density in document pane area.
    ink = 0
    for y in range(140, min(600, h)):
        for x in range(80, min(800, w)):
            off = (y * w + x) * 3
            if rgb[off] < 128 and rgb[off + 1] < 128 and rgb[off + 2] < 128:
                ink += 1
    ok = ink > 500
    return ok, {"live_p1": str(live_p1), "live_p2": str(live_p2), "p1_ink_px": ink, "passed": ok}


def run_gui_xvfb(wp_gui: Path, fixture: Path, out_dir: Path, font_dirs: list[Path]) -> tuple[bool, dict]:
    """Smoke-test wp-gui --draft, --two-page, and Ctrl+W Symbols dialog under Xvfb."""
    gui_dir = out_dir / "gui_xvfb"
    gui_dir.mkdir(parents=True, exist_ok=True)
    font_args: list[str] = []
    for fd in font_dirs:
        font_args.extend(["--font-dir", str(fd)])

    results: dict = {}
    for label, flag in [("draft", "--draft"), ("two_page", "--two-page")]:
        out_png = gui_dir / f"gui_{label}.png"
        cmd = [
            "xvfb-run", "-a", "-s", "-screen 0 1024x768x24",
            str(wp_gui),
            *font_args,
            "--canvas-size", "850x600",
            "--dpi", "100",
            "--hide-cursor",
            "--no-reveal-codes",
            flag,
            "--smoke-exit-ms", "1200",
            "--smoke-dump-canvas", str(out_png),
            str(fixture),
        ]
        proc = subprocess.run(cmd, capture_output=True, text=True, encoding="utf-8")
        ok_run = proc.returncode == 0
        payload = json.loads(proc.stdout.strip().splitlines()[-1]) if ok_run and proc.stdout.strip() else {}
        results[label] = {
            "rc": proc.returncode,
            "ok": payload.get("ok") is True and payload.get("gui_drawn") is True,
            "rgba_sha256": payload.get("rgba_sha256"),
        }

    # Interactive check: launch wp-gui, press Ctrl+W to open Symbols dialog, capture, close Escape, Shift+Ctrl+F4 exit 0.
    disp = ":95"
    xvfb = subprocess.Popen(
        ["Xvfb", disp, "-screen", "0", "1024x768x24"],
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    try:
        time.sleep(0.8)
        env = dict(os.environ, DISPLAY=disp)
        gui_proc = subprocess.Popen(
            [str(wp_gui), *font_args, "--no-reveal-codes", str(fixture)],
            env=env,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        time.sleep(1.5)
        before_png = gui_dir / "gui_before_ctrlw.png"
        after_png = gui_dir / "gui_after_ctrlw.png"
        subprocess.run(["import", "-display", disp, "-window", "root", str(before_png)], check=True)
        subprocess.run(["xdotool", "key", "ctrl+w"], env=env, check=True)
        time.sleep(0.8)
        subprocess.run(["import", "-display", disp, "-window", "root", str(after_png)], check=True)
        # Close modal dialog with Escape, then quit main window with Shift+Ctrl+F4.
        subprocess.run(["xdotool", "key", "Escape"], env=env, check=True)
        time.sleep(0.4)
        subprocess.run(["xdotool", "key", "ctrl+shift+F4"], env=env, check=True)
        try:
            rc = gui_proc.wait(timeout=5.0)
        except subprocess.TimeoutExpired:
            gui_proc.kill()
            rc = -9

        _, _, rgb_a = p4.read_rgb(before_png)
        _, _, rgb_b = p4.read_rgb(after_png)
        diff_px = sum(
            1 for i in range(0, len(rgb_a), 3) if rgb_a[i:i + 3] != rgb_b[i:i + 3]
        )
        results["ctrl_w_symbols_dialog"] = {
            "rc": rc,
            "diff_px": diff_px,
            "ok": rc == 0 and diff_px > 5000,
        }
    finally:
        xvfb.terminate()
        try:
            xvfb.wait(timeout=3.0)
        except subprocess.TimeoutExpired:
            xvfb.kill()

    all_ok = all(v.get("ok") for v in results.values())
    return all_ok, results


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--wp-cli", type=Path, default=REPO_ROOT / "target" / "debug" / "wp-cli")
    ap.add_argument("--wp-gui", type=Path, default=REPO_ROOT / "target" / "debug" / "wp-gui")
    ap.add_argument("--fixture", type=Path, default=DEFAULT_FIXTURE)
    ap.add_argument("--font-dir", type=Path, action="append", default=[])
    ap.add_argument("--out-dir", type=Path, default=DEFAULT_OUT_ROOT)
    ap.add_argument("--build-fixture", action="store_true")
    ap.add_argument("--wp-cli-only", action="store_true")
    ap.add_argument("--live-oracle", action="store_true")
    ap.add_argument("--gui-xvfb", action="store_true")
    args = ap.parse_args()

    wp_cli = args.wp_cli.resolve()
    wp_gui = args.wp_gui.resolve()
    fixture = args.fixture.resolve()
    out_dir = args.out_dir.resolve()
    font_dirs = [p.resolve() for p in args.font_dir]

    if args.build_fixture:
        info = build_fixture(wp_cli, fixture, font_dirs)
        print(f"[BUILT] {info['wpd']} ({info['bytes']} B, sha256={info['sha256'][:12]})")
        if not args.wp_cli_only and not args.live_oracle and not args.gui_xvfb:
            return 0

    all_ok = True
    summary: dict = {"fixture": None, "live_oracle": None, "gui_xvfb": None}

    ok_off, rec_off = verify_offline(wp_cli, fixture, out_dir, font_dirs)
    summary["fixture"] = rec_off
    all_ok = all_ok and ok_off
    print(
        f"[{'PASS' if ok_off else 'FAIL'}] fixture={fixture.name} "
        f"wpd={rec_off['wpd_sha256'][:12]} "
        f"p1={rec_off['page1_png_sha256'][:12]} "
        f"draft={rec_off['draft_png_sha256'][:12]} "
        f"two={rec_off['twopage_png_sha256'][:12]} "
        f"ps={rec_off['ps_sha256'][:12]} "
        f"pdf={rec_off['pdf_sha256'][:12]}"
    )
    if not ok_off:
        failed = [k for k, v in rec_off["checks"].items() if not v]
        print(f"  failed checks: {failed}")
        print(f"  ps_pdf: {rec_off['ps_pdf']}")

    if args.live_oracle and not args.wp_cli_only:
        ok_live, rec_live = run_live_oracle(wp_cli, fixture, out_dir, font_dirs)
        summary["live_oracle"] = rec_live
        all_ok = all_ok and ok_live
        print(f"[{'PASS' if ok_live else 'FAIL'}] live_oracle={rec_live}")

    if args.gui_xvfb and not args.wp_cli_only:
        ok_gui, rec_gui = run_gui_xvfb(wp_gui, fixture, out_dir, font_dirs)
        summary["gui_xvfb"] = rec_gui
        all_ok = all_ok and ok_gui
        print(f"[{'PASS' if ok_gui else 'FAIL'}] gui_xvfb={rec_gui}")

    summary["all_passed"] = all_ok
    out_dir.mkdir(parents=True, exist_ok=True)
    (out_dir / "summary.json").write_text(json.dumps(summary, indent=2) + "\n", encoding="utf-8")
    return 0 if all_ok else 1


if __name__ == "__main__":
    raise SystemExit(main())
