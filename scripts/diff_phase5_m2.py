#!/usr/bin/env python3
"""Phase 5 Milestone 2 verification harness: tables, columns, and styles.

Supports:
- `--wp-cli-only`: offline CI-safe verification of
  `tests/fixtures/phase5_m2_tables_cols_styles.wpd` (styles, 3x3 table w/ spans,
  Newspaper/Balanced/Parallel columns, multi-page table split, Page 1/2/Reveal PNG
  digests, deterministic PS/PDF export, multi-page Ghostscript PS<->PDF parity).
- Default (live probes): also validates all 7 Stage 1 live WP 8.1 probe `.wpd` files
  in `reference/phase5_m2_probes/out/{t1,t2,c1,c2,s1,s2}` with visual ink/gridline metrics.
- `--cross-open-check`: opens `tests/fixtures/phase5_m2_tables_cols_styles.wpd` inside
  live WP 8.1 (`xwp`) under Docker `--tmpfs` + `Xvfb` and captures Page 1, Page 2,
  and Reveal Codes screenshots into a gitignored directory.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import shutil
import subprocess
import sys
from pathlib import Path

SCRIPT_DIR = Path(__file__).resolve().parent
sys.path.insert(0, str(SCRIPT_DIR))
import diff_phase4_replay as p4  # noqa: E402

REPO_ROOT = SCRIPT_DIR.parent
DEFAULT_FIXTURE = REPO_ROOT / "tests" / "fixtures" / "phase5_m2_tables_cols_styles.wpd"
DEFAULT_OUT_ROOT = REPO_ROOT / "reference" / "phase5_m2_diff"
PROBE_OUT = REPO_ROOT / "reference" / "phase5_m2_probes" / "out"


def sha256_file(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def run_session_layout(wp_cli: Path, wpd_path: Path, font_dirs: list[Path]) -> tuple[dict, dict]:
    resps = p4.run_wp_cli_json_commands(
        wp_cli,
        [
            {"cmd": "open_wpd", "path": str(wpd_path)},
            {"cmd": "get_state"},
            {"cmd": "dump_layout"},
        ],
        font_dirs,
    )
    return resps[1], resps[2]


def render_page_png_sha(
    wp_cli: Path,
    wpd_path: Path,
    out_png: Path,
    font_dirs: list[Path],
    page: int = 1,
    reveal_codes: bool = False,
    width: int = 850,
    height: int = 600,
    page_origin_x: int | None = None,
    page_origin_y: int | None = None,
) -> str:
    cfg: dict = {
        "cmd": "set_render_config",
        "width": width,
        "height": height,
        "dpi": 100,
        "show_reveal_codes": reveal_codes,
        "show_cursor": False,
        "page": page,
    }
    if page_origin_x is not None:
        cfg["page_origin_x"] = page_origin_x
    if page_origin_y is not None:
        cfg["page_origin_y"] = page_origin_y
    resps = p4.run_wp_cli_json_commands(
        wp_cli,
        [
            {"cmd": "open_wpd", "path": str(wpd_path)},
            cfg,
            {"cmd": "render_png", "out": str(out_png)},
        ],
        font_dirs,
    )
    return resps[-1]["rgba_sha256"]


def verify_fixture(
    wp_cli: Path, fixture: Path, out_dir: Path, font_dirs: list[Path]
) -> tuple[bool, dict]:
    out_dir.mkdir(parents=True, exist_ok=True)
    state, lay = run_session_layout(wp_cli, fixture, font_dirs)
    pages = lay["pages"]
    style_names = {s["name"] for s in state.get("styles", [])}
    p1_lines = pages[0]["lines"]
    p2_lines = pages[1]["lines"] if len(pages) > 1 else []

    def find_line(lines: list[dict], text: str) -> dict | None:
        for ln in lines:
            if ln["text"] == text:
                return ln
        return None

    h1 = find_line(p1_lines, "WordExact Phase 5 Milestone 2")
    co = find_line(p1_lines, "Centered callout style block")
    n2 = find_line(p1_lines, "Newspaper col 2 line")
    b3 = find_line(p1_lines, "Balanced three")
    pr1c2 = find_line(p1_lines, "P-R1C2")
    pr2c1 = find_line(p1_lines, "P-R2C1")
    pr1c1 = find_line(p1_lines, "P-R1C1")

    checks = {
        "page_count_2": lay["page_count"] == 2,
        "styles_present": {"Heading 1", "EmphChar", "CalloutPara"}.issubset(style_names),
        "heading1_centered": h1 is not None and h1["justification"] == "Center",
        "callout_centered": co is not None and co["justification"] == "Center",
        "table_rules_p1_p2": (
            pages[0].get("table_rule_count", 0) > 0
            and len(pages) > 1
            and pages[1].get("table_rule_count", 0) > 0
        ),
        "newspaper_col2_x": n2 is not None and n2["x_start_wpu"] == 5400,
        "balanced_col2_x": b3 is not None and b3["x_start_wpu"] == 5400,
        "parallel_col2_x": pr1c2 is not None and pr1c2["x_start_wpu"] == 5400,
        "parallel_row_gap_224": (
            pr1c1 is not None
            and pr2c1 is not None
            and (pr2c1["y_top_wpu"] - (pr1c1["y_top_wpu"] + pr1c1["line_height_wpu"])) == 224
        ),
        "split_table_p2_cells": any(ln["text"] == "S5C1" for ln in p2_lines)
        and any(ln["text"] == "S6C3" for ln in p2_lines),
    }

    p1_sha = render_page_png_sha(wp_cli, fixture, out_dir / "fixture_p1.png", font_dirs, page=1)
    p2_sha = render_page_png_sha(wp_cli, fixture, out_dir / "fixture_p2.png", font_dirs, page=2)
    rev_sha = render_page_png_sha(
        wp_cli, fixture, out_dir / "fixture_reveal.png", font_dirs, page=1, reveal_codes=True
    )

    ps_path = out_dir / "phase5_m2.ps"
    pdf_path = out_dir / "phase5_m2.pdf"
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
            and ps_pdf.get("gs_pages") == 2
            and all(d == 0 for d in ps_pdf.get("gs_ps_pdf_diff_px", []))
        )

    ok = all(checks.values()) and ps_pdf_ok
    rec = {
        "fixture": str(fixture),
        "wpd_sha256": sha256_file(fixture),
        "page1_png_sha256": p1_sha,
        "page2_png_sha256": p2_sha,
        "reveal_png_sha256": rev_sha,
        "ps_sha256": ps_pdf["ps_sha256"],
        "pdf_sha256": ps_pdf["pdf_sha256"],
        "checks": checks,
        "ps_pdf": ps_pdf,
        "passed": ok,
    }
    return ok, rec


def compare_visual_probe(
    wp_cli: Path,
    wpd_path: Path,
    live_png: Path,
    out_dir: Path,
    font_dirs: list[Path],
    tag: str,
    y_lo: int = 90,
    y_hi: int = 360,
    page: int = 1,
    page_origin_y: int = 0,
) -> dict:
    crop_path = out_dir / f"{tag}_live_crop.png"
    subprocess.run(
        [
            "convert", str(live_png),
            "-crop", f"{p4.CROP_W}x{p4.CROP_H}+{p4.CROP_X}+{p4.CROP_Y}",
            "+repage", str(crop_path),
        ],
        check=True,
    )
    rw, rh, ref_rgb = p4.read_rgb(crop_path)
    got_png = out_dir / f"{tag}_wordexact.png"
    render_page_png_sha(
        wp_cli,
        wpd_path,
        got_png,
        font_dirs,
        page=page,
        width=rw,
        height=rh,
        page_origin_x=0,
        page_origin_y=page_origin_y,
    )
    _, _, got_rgb = p4.read_rgb(got_png)
    y0 = max(0, y_lo)
    y1 = min(rh, y_hi)
    s0 = y0 * rw * 3
    s1 = y1 * rw * 3
    metrics = p4.black_ink_metrics(rw, max(0, y1 - y0), ref_rgb[s0:s1], got_rgb[s0:s1])
    return {
        "tag": tag,
        "f1_1px": metrics["f1_1px"],
        "precision_1px": metrics["precision_1px"],
        "recall_1px": metrics["recall_1px"],
        "ref_dark": metrics["ref_ink_px"],
        "got_dark": metrics["got_ink_px"],
        "passed": metrics["f1_1px"] >= 0.70,
    }


def verify_live_probes(
    wp_cli: Path, out_dir: Path, font_dirs: list[Path]
) -> tuple[bool, dict]:
    layout_specs = [
        ("t1_basic_table", PROBE_OUT / "t1" / "t1_basic_table.wpd"),
        ("t2_split", PROBE_OUT / "t2" / "t2_split.wpd"),
        ("c1_newspaper_cols", PROBE_OUT / "c1" / "c1_newspaper_cols.wpd"),
        ("c2a_balanced", PROBE_OUT / "c2" / "c2a_balanced.wpd"),
        ("c2b_parallel", PROBE_OUT / "c2" / "c2b_parallel.wpd"),
        ("s1_builtin_styles", PROBE_OUT / "s1" / "s1_builtin_styles.wpd"),
        ("s2_custom_styles", PROBE_OUT / "s2" / "s2_custom_styles.wpd"),
    ]
    results = {}
    all_ok = True
    for name, wpd_path in layout_specs:
        if not wpd_path.is_file():
            results[name] = {"passed": False, "reason": f"missing {wpd_path}"}
            all_ok = False
            continue
        state, lay = run_session_layout(wp_cli, wpd_path, font_dirs)
        pages = lay["pages"]
        if name == "t1_basic_table":
            checks = {
                "page_count_1": lay["page_count"] == 1,
                "table_rules": pages[0]["table_rule_count"] > 0,
                "has_a1_a3": any(l["text"] == "A1" for l in pages[0]["lines"])
                and any(l["text"] == "A3" for l in pages[0]["lines"]),
            }
        elif name == "t2_split":
            checks = {
                "page_count_2": lay["page_count"] == 2,
                "p1_rules": pages[0]["table_rule_count"] > 0,
                "p2_rules": len(pages) > 1 and pages[1]["table_rule_count"] > 0,
            }
        elif name == "c1_newspaper_cols":
            checks = {
                "page_count_1": lay["page_count"] == 1,
                "col2_x_5400": any(
                    "Column two start" in l["text"] and l["x_start_wpu"] == 5400
                    for l in pages[0]["lines"]
                ),
            }
        elif name == "c2a_balanced":
            joined = " ".join(l["text"] for l in pages[0]["lines"])
            checks = {
                "page_count_1": lay["page_count"] == 1,
                "scol_space": "twelve thirteen" in joined,
                "balanced_col2": any(l["x_start_wpu"] == 5400 for l in pages[0]["lines"]),
            }
        elif name == "c2b_parallel":
            r1c2 = next((l for l in pages[0]["lines"] if "R1C2" in l["text"]), None)
            r2c1 = next((l for l in pages[0]["lines"] if "R2C1" in l["text"]), None)
            checks = {
                "page_count_1": lay["page_count"] == 1,
                "col2_x_5400": r1c2 is not None and r1c2["x_start_wpu"] == 5400,
                "row2_present": r2c1 is not None,
            }
        elif name == "s1_builtin_styles":
            snames = {s["name"] for s in state.get("styles", [])}
            mh = next((l for l in pages[0]["lines"] if l["text"] == "Main Heading"), None)
            checks = {
                "heading1_2_decoded": {"Heading 1", "Heading 2"}.issubset(snames),
                "main_heading_centered": mh is not None and mh["justification"] == "Center",
            }
        else:
            snames = {s["name"] for s in state.get("styles", [])}
            checks = {
                "custom_styles_decoded": {"EmphChar", "CalloutPara"}.issubset(snames),
                "page_count_1": lay["page_count"] == 1,
            }
        ok = all(checks.values())
        if not ok:
            all_ok = False
        results[name] = {
            "passed": ok,
            "checks": checks,
            "resolved_font": lay.get("resolved_font"),
            "page_count": lay["page_count"],
        }

    visual = {}
    if shutil.which("identify") and shutil.which("convert"):
        vis_dir = out_dir / "visual_probes"
        vis_dir.mkdir(parents=True, exist_ok=True)
        vis_specs = [
            ("t1", PROBE_OUT / "t1" / "t1_basic_table.wpd", PROBE_OUT / "t1" / "t1_page.png", 95, 290, 1, 0),
            ("c1", PROBE_OUT / "c1" / "c1_newspaper_cols.wpd", PROBE_OUT / "c1" / "c1_page.png", 95, 250, 1, 0),
            ("c2a", PROBE_OUT / "c2" / "c2a_balanced.wpd", PROBE_OUT / "c2" / "c2a_page.png", 95, 160, 1, 0),
            ("c2b", PROBE_OUT / "c2" / "c2b_parallel.wpd", PROBE_OUT / "c2" / "c2b_page.png", 95, 195, 1, 0),
            ("s1", PROBE_OUT / "s1" / "s1_builtin_styles.wpd", PROBE_OUT / "s1" / "s1_page.png", 95, 190, 1, 0),
            ("s2", PROBE_OUT / "s2" / "s2_custom_styles.wpd", PROBE_OUT / "s2" / "s2_page.png", 95, 160, 1, 0),
        ]
        for tag, wpd_p, shot_p, y_lo, y_hi, pg, oy in vis_specs:
            if wpd_p.is_file() and shot_p.is_file():
                visual[tag] = compare_visual_probe(
                    wp_cli, wpd_p, shot_p, vis_dir, font_dirs, tag, y_lo, y_hi, pg, oy
                )
    return all_ok, {"layout_probes": results, "visual_probes": visual}


def run_cross_open_check(fixture: Path, out_dir: Path, display_num: int = 96) -> dict:
    probe_lib_dir = REPO_ROOT / "reference" / "phase5_probes"
    if not probe_lib_dir.is_dir():
        return {"skipped": True, "reason": "reference/phase5_probes missing"}
    sys.path.insert(0, str(probe_lib_dir))
    from wp81_probe_lib import Wp81Session  # noqa: E402

    xdir = out_dir / "cross_open"
    xdir.mkdir(parents=True, exist_ok=True)
    with Wp81Session(fixture, xdir, display_num=display_num, wait_secs=5.5) as wp:
        # WP 8.1 opens this 2-page fixture showing the Page 1 -> Page 2 split table (S1C1..S6C3).
        wp.shot("p2_top.png")
        # Vertical scrollbar track center is x=871; drag thumb to top for Page 1.
        subprocess.run(
            ["xdotool", "mousemove", "871", "300", "mousedown", "1", "mousemove", "871", "110", "mouseup", "1"],
            env=wp.env,
            check=True,
        )
        wp.click(871, 106, wait=0.3)
        wp.click(200, 180, wait=0.5)
        wp.shot("p1_top.png")
        wp.key("alt+F3", wait=0.7)
        wp.shot("p1_reveal.png")

    shots = sorted(p.name for p in xdir.glob("*.png"))
    expected = ["p1_top.png", "p2_top.png", "p1_reveal.png"]
    return {
        "ok": all((xdir / s).is_file() and (xdir / s).stat().st_size > 0 for s in expected),
        "dir": str(xdir),
        "shots": shots,
    }


def main() -> int:
    ap = argparse.ArgumentParser(description="Phase 5 Milestone 2 verification harness")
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
    wp_cli = args.wp_cli.resolve()
    fixture = args.fixture.resolve()

    fix_ok, fix_rec = verify_fixture(wp_cli, fixture, out_dir / "fixture", font_dirs)
    print(
        f"[{'PASS' if fix_ok else 'FAIL'}] fixture={fixture.name} "
        f"wpd={fix_rec['wpd_sha256'][:12]} "
        f"p1={fix_rec['page1_png_sha256'][:12]} "
        f"p2={fix_rec['page2_png_sha256'][:12]} "
        f"rev={fix_rec['reveal_png_sha256'][:12]} "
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
        probes_ok, probes_rec = verify_live_probes(wp_cli, out_dir, font_dirs)
        summary["probes"] = probes_rec
        summary["all_passed"] = summary["all_passed"] and probes_ok
        for name, rec in probes_rec["layout_probes"].items():
            print(f"  [{'PASS' if rec.get('passed') else 'FAIL'}] probe:{name} checks={rec.get('checks')}")
        for tag, vrec in probes_rec["visual_probes"].items():
            print(
                f"  [VIS] {tag}: f1_1px={vrec['f1_1px']} "
                f"prec={vrec['precision_1px']} rec={vrec['recall_1px']} "
                f"dark={vrec['ref_dark']}/{vrec['got_dark']}"
            )

    if args.cross_open_check and not args.wp_cli_only:
        xrec = run_cross_open_check(fixture, out_dir)
        summary["cross_open"] = xrec
        print(f"  [{'PASS' if xrec.get('ok') else 'FAIL'}] cross_open: {xrec.get('shots')}")

    (out_dir / "summary.json").write_text(json.dumps(summary, indent=2) + "\n", encoding="utf-8")
    return 0 if summary["all_passed"] else 1


if __name__ == "__main__":
    sys.exit(main())
