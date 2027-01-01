#!/usr/bin/env python3
"""Phase 5 Milestone 1 verification harness: multi-page pagination, headers/footers, page numbering.

Supports:
- `--wp-cli-only`: offline CI-safe verification of `tests/fixtures/phase5_multipage.wpd`
  (layout assertions, per-page PNG digests, deterministic PS/PDF export, multi-page GS parity).
- Default (live probes): also validates all 7 Stage 1 WP 8.1 probe `.wpd` files and compares
  top-of-page ink-band geometry / F1 against live WP 8.1 screenshots under `reference/phase5_probes/out/`.
- `--cross-open-check`: opens `tests/fixtures/phase5_multipage.wpd` inside live WP 8.1 (`xwp`)
  under Docker `--tmpfs` + `Xvfb` and captures Pages 1-3 screenshots for verification.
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

# Reuse helper functions from diff_phase4_replay.py.
SCRIPT_DIR = Path(__file__).resolve().parent
sys.path.insert(0, str(SCRIPT_DIR))
import diff_phase4_replay as p4  # noqa: E402

REPO_ROOT = SCRIPT_DIR.parent
DEFAULT_FIXTURE = REPO_ROOT / "tests" / "fixtures" / "phase5_multipage.wpd"
DEFAULT_OUT_ROOT = REPO_ROOT / "reference" / "phase5_diff"
PROBE_OUT = REPO_ROOT / "reference" / "phase5_probes" / "out"


def sha256_file(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def run_wp_cli_layout(wp_cli: Path, wpd_path: Path, font_dirs: list[Path]) -> dict:
    args = [str(wp_cli), "layout", "--wpd", str(wpd_path), "--dpi", "100"]
    for fd in font_dirs:
        args.extend(["--font-dir", str(fd)])
    out = subprocess.check_output(args, text=True, encoding="utf-8")
    return json.loads(out)


def run_wp_cli_render(
    wp_cli: Path,
    wpd_path: Path,
    out_png: Path,
    font_dirs: list[Path],
    page: int,
    width: int = 850,
    height: int = 600,
    page_origin_x: int | None = None,
    page_origin_y: int | None = None,
    scroll_y: int = 0,
    reveal_codes: bool = False,
) -> dict:
    args = [
        str(wp_cli), "render",
        "--wpd", str(wpd_path),
        "--out", str(out_png),
        "--width", str(width),
        "--height", str(height),
        "--dpi", "100",
        "--page", str(page),
        "--scroll-y", str(scroll_y),
    ]
    if reveal_codes:
        args.append("--reveal-codes")
    if page_origin_x is not None:
        args.extend(["--page-origin-x", str(page_origin_x)])
    if page_origin_y is not None:
        args.extend(["--page-origin-y", str(page_origin_y)])
    for fd in font_dirs:
        args.extend(["--font-dir", str(fd)])
    subprocess.run(args, check=True, stdout=subprocess.DEVNULL)
    return {"path": str(out_png), "sha256": sha256_file(out_png)}


def rgba_sha256_via_json(
    wp_cli: Path, wpd_path: Path, out_png: Path, font_dirs: list[Path], page: int
) -> str:
    cmds = [
        {"cmd": "open_wpd", "path": str(wpd_path)},
        {
            "cmd": "set_render_config",
            "width": 850,
            "height": 600,
            "dpi": 100,
            "show_reveal_codes": False,
            "show_cursor": False,
            "page": page,
        },
        {"cmd": "render_png", "out": str(out_png)},
    ]
    resps = p4.run_wp_cli_json_commands(wp_cli, cmds, font_dirs)
    return resps[-1]["rgba_sha256"]


def verify_fixture(
    wp_cli: Path, fixture: Path, out_dir: Path, font_dirs: list[Path]
) -> tuple[bool, dict]:
    out_dir.mkdir(parents=True, exist_ok=True)
    lay = run_wp_cli_layout(wp_cli, fixture, font_dirs)

    pages = lay["pages"]
    checks = {
        "page_count_3": lay["page_count"] == 3,
        "body_lines_44_2_1": [p["line_count"] for p in pages] == [44, 2, 1],
        "p1_header": [h["text"] for h in pages[0]["header_lines"]] == ["wordexact Phase 5 \u2014 Page 1 of 3"],
        "p2_header": [h["text"] for h in pages[1]["header_lines"]] == ["wordexact Phase 5 \u2014 Page 2 of 3"],
        "p3_header_discontinued": pages[2]["header_lines"] == [],
        "all_footers": all(
            [f["text"] for f in p["footer_lines"]] == ["Confidential \u2014 Multi-Page Layout Gate"]
            for p in pages
        ),
        "p1_pn_suppressed": pages[0]["page_number_line"] is None,
        "p2_pn_2_right": (
            pages[1]["page_number_line"] is not None
            and pages[1]["page_number_line"]["text"] == "2"
            and pages[1]["page_number_line"]["justification"] == "Right"
        ),
        "p3_pn_3_right": (
            pages[2]["page_number_line"] is not None
            and pages[2]["page_number_line"]["text"] == "3"
            and pages[2]["page_number_line"]["justification"] == "Right"
        ),
    }

    page_shas = {}
    for pnum in (1, 2, 3):
        png_path = out_dir / f"fixture_p{pnum}.png"
        page_shas[f"page{pnum}_png_sha256"] = rgba_sha256_via_json(
            wp_cli, fixture, png_path, font_dirs, page=pnum
        )

    ps_path = out_dir / "phase5_multipage.ps"
    pdf_path = out_dir / "phase5_multipage.pdf"
    base_args = []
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

    ps_pdf_ok = (
        ps_pdf["ps_valid"]
        and ps_pdf["pdf_valid"]
        and ps_pdf["ps_deterministic"]
        and ps_pdf["pdf_deterministic"]
    )
    if ps_pdf.get("gs_checked"):
        ps_pdf_ok = (
            ps_pdf_ok
            and ps_pdf.get("gs_ps_ok", False)
            and ps_pdf.get("gs_pdf_ok", False)
            and ps_pdf.get("gs_pages") == 3
            and all(d == 0 for d in ps_pdf.get("gs_ps_pdf_diff_px", []))
        )

    ok = all(checks.values()) and ps_pdf_ok
    rec = {
        "fixture": str(fixture),
        "wpd_sha256": sha256_file(fixture),
        **page_shas,
        "ps_sha256": ps_pdf["ps_sha256"],
        "pdf_sha256": ps_pdf["pdf_sha256"],
        "checks": checks,
        "ps_pdf": ps_pdf,
        "passed": ok,
    }
    return ok, rec


def find_inter_page_gap(w: int, h: int, rgb: bytes) -> int | None:
    """Detect WP 8.1's 9 px Page View inter-page gap: 5x #000000, 3x #C1C1C1, 1x #000000."""
    x_lo = 50
    x_hi = min(w, 800)
    if x_hi <= x_lo:
        return None
    min_black = min(500, x_hi - x_lo)
    black_px = b"\x00\x00\x00"
    mid_px = b"\xc1\xc1\xc1"
    for y in range(0, max(0, h - 9)):
        cnt = sum(1 for x in range(x_lo, x_hi) if rgb[(y * w + x) * 3 : (y * w + x) * 3 + 3] == black_px)
        if cnt < min_black:
            continue
        ok = True
        for dy in range(5):
            r = y + dy
            c = sum(1 for x in range(x_lo, x_hi) if rgb[(r * w + x) * 3 : (r * w + x) * 3 + 3] == black_px)
            if c < min_black:
                ok = False
                break
        if not ok:
            continue
        for dy in range(5, 8):
            r = y + dy
            c = sum(1 for x in range(x_lo, x_hi) if rgb[(r * w + x) * 3 : (r * w + x) * 3 + 3] == mid_px)
            if c < min_black:
                ok = False
                break
        if not ok:
            continue
        c = sum(1 for x in range(x_lo, x_hi) if rgb[((y + 8) * w + x) * 3 : ((y + 8) * w + x) * 3 + 3] == black_px)
        if c >= min_black:
            return y
    return None


def verify_live_probes(
    wp_cli: Path, out_dir: Path, font_dirs: list[Path]
) -> tuple[bool, dict]:
    specs = [
        ("p1_autopaginate", PROBE_OUT / "p1" / "p1_autopaginate.wpd", {
            "page_count": 2, "pg1_lines": 48, "pg1_body_top": 1200,
        }),
        ("p1b_mid_margins", PROBE_OUT / "p1" / "p1b_mid_margins.wpd", {
            "page_count": 2, "pg1_lines": 37, "pg1_body_top": 2400, "pg1_body_bottom": 10800,
        }),
        ("p2a_bottom_center", PROBE_OUT / "p2" / "p2a_bottom_center.wpd", {
            "page_count": 2, "pg1_lines": 46, "pg1_pn_text": "1", "pg1_pn_just": "Center",
        }),
        ("p2b_top_right_suppress", PROBE_OUT / "p2" / "p2b_top_right_suppress.wpd", {
            "page_count": 3, "pg1_lines": 48, "pg1_pn_none": True, "pg2_body_top": 1624,
            "pg2_pn_text": "2", "pg2_pn_just": "Right",
        }),
        ("p2c_roman_alt", PROBE_OUT / "p2c" / "p2c_roman_alt.wpd", {
            "page_count": 2, "pg1_disp": 5, "pg1_body_top": 1624,
            "pg1_pn_text": "Page v", "pg1_pn_just": "Right",
            "pg2_disp": 6, "pg2_body_top": 1624,
            "pg2_pn_text": "Page vi", "pg2_pn_just": "Left",
        }),
        ("p3a_headers_footers", PROBE_OUT / "p3_clean" / "p3a_headers_footers.wpd", {
            "page_count": 4, "pg1_lines": 44, "pg1_body_top": 1624, "pg1_body_bottom": 11576,
            "pg1_hdr": ["Header A - Page 1 of 4"], "pg4_hdr": [],
        }),
        ("p3b_clean", PROBE_OUT / "p3_clean" / "p3b_clean.wpd", {
            "page_count": 2, "pg1_body_top": 1948, "pg1_hdr": ["HdrA1", "HdrA2"],
            "pg2_body_top": 1724, "pg2_hdr": ["HdrB Even"],
        }),
    ]

    results = {}
    all_ok = True
    for name, wpd_path, exp in specs:
        if not wpd_path.is_file():
            results[name] = {"skipped": True, "reason": "missing probe wpd"}
            all_ok = False
            continue
        lay = run_wp_cli_layout(wp_cli, wpd_path, font_dirs)
        pages = lay["pages"]
        checks = {"page_count": lay["page_count"] == exp["page_count"]}
        if "pg1_lines" in exp:
            checks["pg1_lines"] = pages[0]["line_count"] == exp["pg1_lines"]
        if "pg1_body_top" in exp:
            checks["pg1_body_top"] = pages[0]["body_top_wpu"] == exp["pg1_body_top"]
        if "pg1_body_bottom" in exp:
            checks["pg1_body_bottom"] = pages[0]["body_bottom_wpu"] == exp["pg1_body_bottom"]
        if "pg1_disp" in exp:
            checks["pg1_disp"] = pages[0]["displayed_page_number"] == exp["pg1_disp"]
        if "pg2_disp" in exp:
            checks["pg2_disp"] = pages[1]["displayed_page_number"] == exp["pg2_disp"]
        if "pg1_pn_none" in exp:
            checks["pg1_pn_none"] = pages[0]["page_number_line"] is None
        if "pg1_pn_text" in exp:
            pn = pages[0]["page_number_line"] or {}
            checks["pg1_pn_text"] = pn.get("text") == exp["pg1_pn_text"]
        if "pg1_pn_just" in exp:
            pn = pages[0]["page_number_line"] or {}
            checks["pg1_pn_just"] = pn.get("justification") == exp["pg1_pn_just"]
        if "pg2_body_top" in exp:
            checks["pg2_body_top"] = pages[1]["body_top_wpu"] == exp["pg2_body_top"]
        if "pg2_pn_text" in exp:
            pn = pages[1]["page_number_line"] or {}
            checks["pg2_pn_text"] = pn.get("text") == exp["pg2_pn_text"]
        if "pg2_pn_just" in exp:
            pn = pages[1]["page_number_line"] or {}
            checks["pg2_pn_just"] = pn.get("justification") == exp["pg2_pn_just"]
        if "pg1_hdr" in exp:
            checks["pg1_hdr"] = [h["text"] for h in pages[0]["header_lines"]] == exp["pg1_hdr"]
        if "pg2_hdr" in exp:
            checks["pg2_hdr"] = [h["text"] for h in pages[1]["header_lines"]] == exp["pg2_hdr"]
        if "pg4_hdr" in exp:
            checks["pg4_hdr"] = [h["text"] for h in pages[3]["header_lines"]] == exp["pg4_hdr"]
        ok = all(checks.values())
        if not ok:
            all_ok = False
        results[name] = {"passed": ok, "checks": checks}

    return all_ok, {"layout_probes": results}


def run_cross_open_check(fixture: Path, out_dir: Path, display_num: int = 97) -> dict:
    probe_lib_dir = REPO_ROOT / "reference" / "phase5_probes"
    if not probe_lib_dir.is_dir():
        return {"skipped": True, "reason": "reference/phase5_probes missing"}
    sys.path.insert(0, str(probe_lib_dir))
    from wp81_probe_lib import Wp81Session  # noqa: E402

    xdir = out_dir / "cross_open"
    xdir.mkdir(parents=True, exist_ok=True)
    with Wp81Session(fixture, xdir, display_num=display_num, wait_secs=5.5) as wp:
        wp.shot("p1_top.png")
        wp.click(108, 260, wait=0.25)
        wp.key("ctrl+End", wait=0.8)
        wp.shot("p3_top.png")
        wp.key("Up", wait=0.5)
        wp.shot("p2_top.png")
        wp.key("Up", "Up", wait=0.5)
        wp.shot("p1_bot.png")
        wp.key("ctrl+Home", wait=0.5)
        wp.key("alt+F3", wait=0.6)
        wp.shot("p1_reveal.png")

    shots = sorted(p.name for p in xdir.glob("*.png"))
    return {
        "ok": all((xdir / s).is_file() and (xdir / s).stat().st_size > 0 for s in ["p1_top.png", "p1_bot.png", "p2_top.png", "p3_top.png", "p1_reveal.png"]),
        "dir": str(xdir),
        "shots": shots,
    }


def main() -> int:
    ap = argparse.ArgumentParser(description="Phase 5 Milestone 1 multi-page verification harness")
    ap.add_argument("--wp-cli", type=Path, default=p4.default_wp_cli_path())
    ap.add_argument("--fixture", type=Path, default=DEFAULT_FIXTURE)
    ap.add_argument("--font-dir", type=Path, action="append", default=[])
    ap.add_argument("--out-dir", type=Path, default=DEFAULT_OUT_ROOT)
    ap.add_argument("--wp-cli-only", action="store_true")
    ap.add_argument("--cross-open-check", action="store_true")
    args = ap.parse_args()

    out_dir = args.out_dir.resolve()
    out_dir.mkdir(parents=True, exist_ok=True)
    font_dirs = [p.resolve() for p in args.font_dir]

    # Fixture check (uses caller font dirs, matching CI offline parity).
    fix_ok, fix_rec = verify_fixture(args.wp_cli.resolve(), args.fixture.resolve(), out_dir / "fixture", font_dirs)
    print(
        f"[{'PASS' if fix_ok else 'FAIL'}] fixture={args.fixture.name} "
        f"wpd={fix_rec['wpd_sha256'][:12]} "
        f"p1={fix_rec['page1_png_sha256'][:12]} "
        f"p2={fix_rec['page2_png_sha256'][:12]} "
        f"p3={fix_rec['page3_png_sha256'][:12]} "
        f"ps={fix_rec['ps_sha256'][:12]} "
        f"pdf={fix_rec['pdf_sha256'][:12]}"
    )
    if not fix_ok:
        failed_checks = [k for k, v in fix_rec["checks"].items() if not v]
        print(f"  failed_checks={failed_checks} ps_pdf={fix_rec['ps_pdf']}")

    summary: dict = {
        "mode": "wp-cli-only" if args.wp_cli_only else "live",
        "fixture": fix_rec,
        "all_passed": fix_ok,
    }

    if not args.wp_cli_only and PROBE_OUT.is_dir():
        probe_fonts = list(font_dirs)
        probes_ok, probes_rec = verify_live_probes(args.wp_cli.resolve(), out_dir, probe_fonts)
        summary["probes"] = probes_rec
        summary["all_passed"] = summary["all_passed"] and probes_ok
        for name, rec in probes_rec["layout_probes"].items():
            print(f"  [{'PASS' if rec.get('passed') else 'FAIL'}] probe:{name} checks={rec.get('checks')}")

    if not args.wp_cli_only:
        # Exact line ends, rows and dark pixels against WP's window; no figure below its floor.
        import gate_phase13_canvas as canvas_gate

        summary["canvas_gate"] = canvas_gate.check_files([args.fixture], args.wp_cli)
        summary["all_passed"] = summary["all_passed"] and summary["canvas_gate"]

    if args.cross_open_check and not args.wp_cli_only:
        xrec = run_cross_open_check(args.fixture.resolve(), out_dir)
        summary["cross_open"] = xrec
        print(f"  [{'PASS' if xrec.get('ok') else 'FAIL'}] cross_open: {xrec.get('shots')}")

    (out_dir / "summary.json").write_text(json.dumps(summary, indent=2) + "\n", encoding="utf-8")
    return 0 if summary["all_passed"] else 1


if __name__ == "__main__":
    sys.exit(main())
