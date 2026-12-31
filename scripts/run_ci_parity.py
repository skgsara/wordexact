#!/usr/bin/env python3
"""Cross-platform parity digest generator for CI and local multi-arch verification.

Runs the 5 Phase 3 wp-gui canvas parity checks (including native FLTK smoke launch),
plus the Phase 4 (6 scenarios), Phase 5 (M1–M4), and Phase 9 (M1–M4) offline deterministic wp-cli suites,
asserts the exact bundled FreeType version, and writes parity-<platform>.json.
"""

from __future__ import annotations

import argparse
import json
import os
import pathlib
import platform
import subprocess
import sys


def run_case(
    name: str,
    exe: pathlib.Path,
    args: list[str],
    expected_ft: str,
    env: dict[str, str] | None = None,
    use_xvfb: bool = False,
) -> dict:
    cmd = [str(exe), *args]
    if use_xvfb:
        cmd = ["xvfb-run", "-a", "-s", "-screen 0 1024x768x24", *cmd]
    proc = subprocess.run(cmd, env=env, text=True, encoding="utf-8", capture_output=True)
    if proc.returncode != 0:
        raise RuntimeError(
            f"{name} failed (rc={proc.returncode}):\nstdout={proc.stdout}\nstderr={proc.stderr}"
        )
    raw = proc.stdout.strip()
    line = raw.splitlines()[-1]
    data = json.loads(line)
    if data.get("ok") is not True:
        raise AssertionError(f"{name} failed: {data}")
    ft_ver = data.get("freetype_version")
    if expected_ft and ft_ver != expected_ft:
        raise AssertionError(
            f"{name} freetype_version={ft_ver!r} != expected {expected_ft!r}"
        )
    print(
        f"{name}: {data['rgba_sha256']} "
        f"(font={data.get('resolved_font')!r}, ft={ft_ver!r})"
    )
    return data


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--platform", required=True, help="Matrix platform key (e.g. linux-x86_64)")
    ap.add_argument("--target", required=True, help="Rust target triple")
    ap.add_argument("--wp-gui", type=pathlib.Path, required=True)
    ap.add_argument("--wp-cli", type=pathlib.Path, required=True)
    ap.add_argument("--font-dir", type=pathlib.Path, required=True)
    ap.add_argument("--out-dir", type=pathlib.Path, required=True)
    ap.add_argument("--use-xvfb", action="store_true")
    ap.add_argument("--expected-freetype", default="2.13.2")
    ap.add_argument("--extra-wp-gui-no-pango", type=pathlib.Path, default=None)
    args = ap.parse_args()

    exe = args.wp_gui.resolve()
    cli = args.wp_cli.resolve()
    font_dir = str(args.font_dir.resolve())
    out_dir = args.out_dir.resolve()
    out_dir.mkdir(parents=True, exist_ok=True)
    empty_font_dir = out_dir / "empty-fonts"
    empty_font_dir.mkdir(exist_ok=True)
    fixture = "tests/fixtures/phase2_gate.wpd"

    env_fallback = dict(os.environ, WORDEXACT_FONT_DIR=str(empty_font_dir.resolve()))
    results: dict[str, dict] = {}

    # 1. Bundled TeX Gyre fallback fonts (zero font files on disk).
    for label, reveal_flag in [
        ("fallback_plain", "--no-reveal-codes"),
        ("fallback_reveal", "--reveal-codes"),
    ]:
        png = out_dir / f"{label}.png"
        results[label] = run_case(
            label,
            exe,
            [
                "--font-dir",
                str(empty_font_dir.resolve()),
                "--canvas-size",
                "850x600",
                "--dpi",
                "100",
                "--hide-cursor",
                reveal_flag,
                "--dump-canvas",
                str(png),
                fixture,
            ],
            expected_ft=args.expected_freetype,
            env=env_fallback,
        )

    # 2. Identical staged Bitstream Charter Type 1 font across all platforms.
    for label, reveal_flag in [
        ("type1_plain", "--no-reveal-codes"),
        ("type1_reveal", "--reveal-codes"),
    ]:
        png = out_dir / f"{label}.png"
        results[label] = run_case(
            label,
            exe,
            [
                "--font-dir",
                font_dir,
                "--canvas-size",
                "850x600",
                "--dpi",
                "100",
                "--hide-cursor",
                reveal_flag,
                "--dump-canvas",
                str(png),
                fixture,
            ],
            expected_ft=args.expected_freetype,
        )

    # 3. Native FLTK window smoke launch (wrapped in xvfb-run on Linux).
    smoke_png = out_dir / "native_gui_smoke.png"
    smoke = run_case(
        "native_gui_smoke",
        exe,
        [
            "--font-dir",
            font_dir,
            "--canvas-size",
            "850x600",
            "--dpi",
            "100",
            "--hide-cursor",
            "--reveal-codes",
            "--smoke-exit-ms",
            "1500",
            "--smoke-dump-canvas",
            str(smoke_png),
            fixture,
        ],
        expected_ft=args.expected_freetype,
        use_xvfb=args.use_xvfb,
    )
    if smoke.get("gui_drawn") is not True:
        raise AssertionError(f"Native FLTK window did not paint: {smoke}")
    if smoke["rgba_sha256"] != results["type1_reveal"]["rgba_sha256"]:
        raise AssertionError(
            f"Smoke canvas hash {smoke['rgba_sha256']} != headless {results['type1_reveal']['rgba_sha256']}"
        )
    results["native_gui_smoke"] = smoke

    # Optional extra smoke verification for Linux no-pango build.
    extra_no_pango_sha = None
    if args.extra_wp_gui_no_pango is not None:
        np_exe = args.extra_wp_gui_no_pango.resolve()
        np_png = out_dir / "no_pango_gui_smoke.png"
        np_smoke = run_case(
            "no_pango_gui_smoke",
            np_exe,
            [
                "--font-dir",
                font_dir,
                "--canvas-size",
                "850x600",
                "--dpi",
                "100",
                "--hide-cursor",
                "--reveal-codes",
                "--smoke-exit-ms",
                "1500",
                "--smoke-dump-canvas",
                str(np_png),
                fixture,
            ],
            expected_ft=args.expected_freetype,
            use_xvfb=args.use_xvfb,
        )
        if np_smoke.get("gui_drawn") is not True:
            raise AssertionError(f"no-pango FLTK window did not paint: {np_smoke}")
        if np_smoke["rgba_sha256"] != results["type1_reveal"]["rgba_sha256"]:
            raise AssertionError(
                f"no-pango smoke hash {np_smoke['rgba_sha256']} != {results['type1_reveal']['rgba_sha256']}"
            )
        extra_no_pango_sha = np_smoke["rgba_sha256"]

    # 4. Phase 4 offline differential scenario replay (6 scenarios, 29 digests).
    phase4_dir = out_dir / "phase4"
    subprocess.run(
        [
            sys.executable,
            "scripts/diff_phase4_replay.py",
            "--wp-cli-only",
            "--wp-cli",
            str(cli),
            "--font-dir",
            font_dir,
            "--out-dir",
            str(phase4_dir),
        ],
        check=True,
    )
    p4_summary = json.loads((phase4_dir / "summary.json").read_text(encoding="utf-8"))
    if p4_summary.get("all_passed") is not True:
        raise AssertionError(f"Phase 4 offline replay failed: {p4_summary}")
    p4_digests = {}
    for sname, srec in sorted(p4_summary["scenarios"].items()):
        ps_pdf = srec.get("ps_pdf") or {}
        p4_digests[sname] = {
            "wpd_sha256": srec["wpd_sha256"],
            "page_rgba_sha256": srec["page_rgba_sha256"],
            "reveal_rgba_sha256": srec.get("reveal_rgba_sha256"),
            "ps_sha256": ps_pdf.get("ps_sha256"),
            "pdf_sha256": ps_pdf.get("pdf_sha256"),
        }
        print(
            f"phase4:{sname}: wpd={srec['wpd_sha256'][:12]} "
            f"png={srec['page_rgba_sha256'][:12]} "
            f"ps={(ps_pdf.get('ps_sha256') or 'n/a')[:12]} "
            f"pdf={(ps_pdf.get('pdf_sha256') or 'n/a')[:12]}"
        )

    # 5. Phase 5 Milestone 1 (multi-page, headers/footers, page numbers).
    phase5_dir = out_dir / "phase5"
    subprocess.run(
        [
            sys.executable,
            "scripts/diff_phase5_multipage.py",
            "--wp-cli-only",
            "--wp-cli",
            str(cli),
            "--font-dir",
            font_dir,
            "--out-dir",
            str(phase5_dir),
        ],
        check=True,
    )
    p5_summary = json.loads((phase5_dir / "summary.json").read_text(encoding="utf-8"))
    if p5_summary.get("all_passed") is not True:
        raise AssertionError(f"Phase 5 M1 offline verification failed: {p5_summary}")
    p5_fix = p5_summary["fixture"]
    p5_digests = {
        "wpd_sha256": p5_fix["wpd_sha256"],
        "page1_png_sha256": p5_fix["page1_png_sha256"],
        "page2_png_sha256": p5_fix["page2_png_sha256"],
        "page3_png_sha256": p5_fix["page3_png_sha256"],
        "ps_sha256": p5_fix["ps_sha256"],
        "pdf_sha256": p5_fix["pdf_sha256"],
    }
    print(
        f"phase5_multipage: wpd={p5_digests['wpd_sha256'][:12]} "
        f"p1={p5_digests['page1_png_sha256'][:12]} "
        f"p2={p5_digests['page2_png_sha256'][:12]} "
        f"p3={p5_digests['page3_png_sha256'][:12]} "
        f"ps={p5_digests['ps_sha256'][:12]} "
        f"pdf={p5_digests['pdf_sha256'][:12]}"
    )

    # 6. Phase 5 Milestone 2 (tables, columns, styles).
    phase5_m2_dir = out_dir / "phase5_m2"
    subprocess.run(
        [
            sys.executable,
            "scripts/diff_phase5_m2.py",
            "--wp-cli-only",
            "--wp-cli",
            str(cli),
            "--font-dir",
            font_dir,
            "--out-dir",
            str(phase5_m2_dir),
        ],
        check=True,
    )
    p5m2_summary = json.loads((phase5_m2_dir / "summary.json").read_text(encoding="utf-8"))
    if p5m2_summary.get("all_passed") is not True:
        raise AssertionError(f"Phase 5 M2 offline verification failed: {p5m2_summary}")
    p5m2_fix = p5m2_summary["fixture"]
    p5m2_digests = {
        "wpd_sha256": p5m2_fix["wpd_sha256"],
        "page1_png_sha256": p5m2_fix["page1_png_sha256"],
        "page2_png_sha256": p5m2_fix["page2_png_sha256"],
        "reveal_png_sha256": p5m2_fix["reveal_png_sha256"],
        "ps_sha256": p5m2_fix["ps_sha256"],
        "pdf_sha256": p5m2_fix["pdf_sha256"],
    }
    print(
        f"phase5_m2: wpd={p5m2_digests['wpd_sha256'][:12]} "
        f"p1={p5m2_digests['page1_png_sha256'][:12]} "
        f"p2={p5m2_digests['page2_png_sha256'][:12]} "
        f"rev={p5m2_digests['reveal_png_sha256'][:12]} "
        f"ps={p5m2_digests['ps_sha256'][:12]} "
        f"pdf={p5m2_digests['pdf_sha256'][:12]}"
    )

    # 7. Phase 5 Milestone 3 (PS/PDF export engine, Type 1 embedding, page subset).
    phase5_m3_dir = out_dir / "phase5_m3"
    subprocess.run(
        [
            sys.executable,
            "scripts/diff_phase5_m3.py",
            "--wp-cli-only",
            "--wp-cli",
            str(cli),
            "--font-dir",
            font_dir,
            "--out-dir",
            str(phase5_m3_dir),
        ],
        check=True,
    )
    p5m3_summary = json.loads((phase5_m3_dir / "summary.json").read_text(encoding="utf-8"))
    if p5m3_summary.get("all_passed") is not True:
        raise AssertionError(f"Phase 5 M3 offline verification failed: {p5m3_summary}")
    p5m3_fix = p5m3_summary["fixture"]
    p5m3_digests = {
        "wpd_sha256": p5m3_fix["wpd_sha256"],
        "base14_ps_sha256": p5m3_fix["base14_ps_sha256"],
        "base14_pdf_sha256": p5m3_fix["base14_pdf_sha256"],
        "embed_ps_sha256": p5m3_fix["embed_ps_sha256"],
        "embed_pdf_sha256": p5m3_fix["embed_pdf_sha256"],
        "subset_pdf_sha256": p5m3_fix["subset_pdf_sha256"],
    }
    print(
        f"phase5_m3: wpd={p5m3_digests['wpd_sha256'][:12]} "
        f"b14ps={p5m3_digests['base14_ps_sha256'][:12]} "
        f"b14pdf={p5m3_digests['base14_pdf_sha256'][:12]} "
        f"embps={p5m3_digests['embed_ps_sha256'][:12]} "
        f"embpdf={p5m3_digests['embed_pdf_sha256'][:12]} "
        f"subpdf={p5m3_digests['subset_pdf_sha256'][:12]}"
    )

    # 8. Phase 5 Milestone 4 (macros, prefs, find/replace, case, summary 0x12).
    phase5_m4_dir = out_dir / "phase5_m4"
    subprocess.run(
        [
            sys.executable,
            "scripts/diff_phase5_m4.py",
            "--wp-cli-only",
            "--wp-cli",
            str(cli),
            "--font-dir",
            font_dir,
            "--out-dir",
            str(phase5_m4_dir),
        ],
        check=True,
    )
    p5m4_summary = json.loads((phase5_m4_dir / "summary.json").read_text(encoding="utf-8"))
    if p5m4_summary.get("all_passed") is not True:
        raise AssertionError(f"Phase 5 M4 offline verification failed: {p5m4_summary}")
    p5m4_art = p5m4_summary["artifacts"]
    p5m4_digests = {
        "m1_wpd_sha256": p5m4_art["m1_wpd_sha256"],
        "m1_png_sha256": p5m4_art["m1_png_sha256"],
        "m2_wpd_sha256": p5m4_art["m2_wpd_sha256"],
        "recorded_wcm_sha256": p5m4_art["recorded_wcm_sha256"],
        "prefs_png_sha256": p5m4_art["prefs_png_sha256"],
        "summary_wpd_sha256": p5m4_art["summary_wpd_sha256"],
    }
    print(
        f"phase5_m4: m1wpd={p5m4_digests['m1_wpd_sha256'][:12]} "
        f"m1png={p5m4_digests['m1_png_sha256'][:12]} "
        f"m2wpd={p5m4_digests['m2_wpd_sha256'][:12]} "
        f"recwcm={p5m4_digests['recorded_wcm_sha256'][:12]} "
        f"prefpng={p5m4_digests['prefs_png_sha256'][:12]} "
        f"sumwpd={p5m4_digests['summary_wpd_sha256'][:12]}"
    )

    # 9. Phase 9 Milestone 1 (typography, tabs, hyphenation, keep/center/advance/delay, views, WP charsets).
    phase9_m1_dir = out_dir / "phase9_m1"
    subprocess.run(
        [
            sys.executable,
            "scripts/diff_phase9_m1.py",
            "--wp-cli-only",
            "--wp-cli",
            str(cli),
            "--font-dir",
            font_dir,
            "--out-dir",
            str(phase9_m1_dir),
        ],
        check=True,
    )
    p9m1_summary = json.loads((phase9_m1_dir / "summary.json").read_text(encoding="utf-8"))
    if p9m1_summary.get("all_passed") is not True:
        raise AssertionError(f"Phase 9 M1 offline verification failed: {p9m1_summary}")
    p9m1_fix = p9m1_summary["fixture"]
    p9m1_digests = {
        "wpd_sha256": p9m1_fix["wpd_sha256"],
        "page1_png_sha256": p9m1_fix["page1_png_sha256"],
        "draft_png_sha256": p9m1_fix["draft_png_sha256"],
        "twopage_png_sha256": p9m1_fix["twopage_png_sha256"],
        "ps_sha256": p9m1_fix["ps_sha256"],
        "pdf_sha256": p9m1_fix["pdf_sha256"],
    }
    print(
        f"phase9_m1: wpd={p9m1_digests['wpd_sha256'][:12]} "
        f"p1={p9m1_digests['page1_png_sha256'][:12]} "
        f"draft={p9m1_digests['draft_png_sha256'][:12]} "
        f"two={p9m1_digests['twopage_png_sha256'][:12]} "
        f"ps={p9m1_digests['ps_sha256'][:12]} "
        f"pdf={p9m1_digests['pdf_sha256'][:12]}"
    )

    # 10. Phase 9 Milestone 2 (footnotes/endnotes, watermarks, comments, bookmarks, hyperlinks, outlines/counters, generate, master/subdocs, compare).
    phase9_m2_dir = out_dir / "phase9_m2"
    subprocess.run(
        [
            sys.executable,
            "scripts/diff_phase9_m2.py",
            "--wp-cli-only",
            "--wp-cli",
            str(cli),
            "--font-dir",
            font_dir,
            "--out-dir",
            str(phase9_m2_dir),
        ],
        check=True,
    )
    p9m2_summary = json.loads((phase9_m2_dir / "summary.json").read_text(encoding="utf-8"))
    if p9m2_summary.get("all_passed") is not True:
        raise AssertionError(f"Phase 9 M2 offline verification failed: {p9m2_summary}")
    p9m2_fix = p9m2_summary["fixture"]
    p9m2_digests = {
        "wpd_sha256": p9m2_fix["wpd_sha256"],
        "page1_png_sha256": p9m2_fix["page1_png_sha256"],
        "page2_png_sha256": p9m2_fix["page2_png_sha256"],
        "compare_wpd_sha256": p9m2_fix["compare_wpd_sha256"],
        "ps_sha256": p9m2_fix["ps_sha256"],
        "pdf_sha256": p9m2_fix["pdf_sha256"],
    }
    print(
        f"phase9_m2: wpd={p9m2_digests['wpd_sha256'][:12]} "
        f"p1={p9m2_digests['page1_png_sha256'][:12]} "
        f"p2={p9m2_digests['page2_png_sha256'][:12]} "
        f"cmp={p9m2_digests['compare_wpd_sha256'][:12]} "
        f"ps={p9m2_digests['ps_sha256'][:12]} "
        f"pdf={p9m2_digests['pdf_sha256'][:12]}"
    )

    # 11. Phase 9 Milestone 3 (graphics boxes, WPG/raster/EPS, vector/chart, equations, Table Pro, floating cells).
    phase9_m3_dir = out_dir / "phase9_m3"
    subprocess.run(
        [
            sys.executable,
            "scripts/diff_phase9_m3.py",
            "--wp-cli-only",
            "--wp-cli",
            str(cli),
            "--font-dir",
            font_dir,
            "--out-dir",
            str(phase9_m3_dir),
        ],
        check=True,
    )
    p9m3_summary = json.loads((phase9_m3_dir / "summary.json").read_text(encoding="utf-8"))
    if p9m3_summary.get("all_passed") is not True:
        raise AssertionError(f"Phase 9 M3 offline verification failed: {p9m3_summary}")
    p9m3_fix = p9m3_summary["fixture"]
    p9m3_digests = {
        "wpd_sha256": p9m3_fix["wpd_sha256"],
        "page1_png_sha256": p9m3_fix["page1_png_sha256"],
        "page2_png_sha256": p9m3_fix["page2_png_sha256"],
        "page3_png_sha256": p9m3_fix["page3_png_sha256"],
        "ps_sha256": p9m3_fix["ps_sha256"],
        "pdf_sha256": p9m3_fix["pdf_sha256"],
    }
    print(
        f"phase9_m3: wpd={p9m3_digests['wpd_sha256'][:12]} "
        f"p1={p9m3_digests['page1_png_sha256'][:12]} "
        f"p2={p9m3_digests['page2_png_sha256'][:12]} "
        f"p3={p9m3_digests['page3_png_sha256'][:12]} "
        f"ps={p9m3_digests['ps_sha256'][:12]} "
        f"pdf={p9m3_digests['pdf_sha256'][:12]}"
    )

    # 12. Phase 9 Milestone 4 (proofing, QuickCorrect, thesaurus, mail merge, envelopes/labels, sort, converters, print, full macro).
    phase9_m4_dir = out_dir / "phase9_m4"
    subprocess.run(
        [
            sys.executable,
            "scripts/diff_phase9_m4.py",
            "--wp-cli-only",
            "--wp-cli",
            str(cli),
            "--font-dir",
            font_dir,
            "--out-dir",
            str(phase9_m4_dir),
        ],
        check=True,
    )
    p9m4_summary = json.loads((phase9_m4_dir / "summary.json").read_text(encoding="utf-8"))
    if p9m4_summary.get("all_passed") is not True:
        raise AssertionError(f"Phase 9 M4 offline verification failed: {p9m4_summary}")
    p9m4_art = p9m4_summary["artifacts"]
    p9m4_digests = {
        "merged_wpd_sha256": p9m4_art["merged_wpd_sha256"],
        "spell_png_sha256": p9m4_art["spell_png_sha256"],
        "envelope_pdf_sha256": p9m4_art["envelope_pdf_sha256"],
        "rtf_roundtrip_wpd_sha256": p9m4_art["rtf_roundtrip_wpd_sha256"],
        "html_roundtrip_wpd_sha256": p9m4_art["html_roundtrip_wpd_sha256"],
        "macro_m4_wpd_sha256": p9m4_art["macro_m4_wpd_sha256"],
    }
    print(
        f"phase9_m4: merged={p9m4_digests['merged_wpd_sha256'][:12]} "
        f"spell={p9m4_digests['spell_png_sha256'][:12]} "
        f"env_pdf={p9m4_digests['envelope_pdf_sha256'][:12]} "
        f"rtf={p9m4_digests['rtf_roundtrip_wpd_sha256'][:12]} "
        f"html={p9m4_digests['html_roundtrip_wpd_sha256'][:12]} "
        f"mac={p9m4_digests['macro_m4_wpd_sha256'][:12]}"
    )

    report = {
        "platform": args.platform,
        "target": args.target,
        "runner_os": os.environ.get("RUNNER_OS", platform.system()),
        "freetype_version": smoke.get("freetype_version"),
        "no_pango_smoke_sha256": extra_no_pango_sha,
        "cases": results,
        "phase4_scenarios": p4_digests,
        "phase5_multipage": p5_digests,
        "phase5_m2": p5m2_digests,
        "phase5_m3": p5m3_digests,
        "phase5_m4": p5m4_digests,
        "phase9_m1": p9m1_digests,
        "phase9_m2": p9m2_digests,
        "phase9_m3": p9m3_digests,
        "phase9_m4": p9m4_digests,
    }
    out_file = out_dir / f"parity-{args.platform}.json"
    out_file.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(f"Wrote {out_file}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
