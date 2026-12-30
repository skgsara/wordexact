#!/usr/bin/env python3
"""Verify bit-exact parity across all 82 canvas/Phase-4/Phase-5/Phase-9-M1/M2/M3/M4 digests and FreeType version."""

from __future__ import annotations

import argparse
import json
import pathlib
import sys


def parse_platforms(raw: str) -> list[str]:
    stripped = raw.strip()
    if stripped.startswith("["):
        return list(json.loads(stripped))
    return [p.strip() for p in stripped.split(",") if p.strip()]


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--reports-dir", type=pathlib.Path, required=True)
    ap.add_argument("--platforms", required=True, help="JSON array or comma-separated platform keys")
    ap.add_argument("--expected-freetype", default="2.13.2")
    args = ap.parse_args()

    platforms = parse_platforms(args.platforms)
    if not platforms:
        print("Error: no platforms specified", file=sys.stderr)
        return 1

    reports: dict[str, dict] = {}
    for plat in platforms:
        p = args.reports_dir / f"parity-{plat}.json"
        if not p.is_file():
            print(f"Error: missing parity report {p}", file=sys.stderr)
            return 1
        reports[plat] = json.loads(p.read_text(encoding="utf-8"))

    failed = False
    total_checks = 0

    # Assert pinned FreeType version across all platforms.
    ft_versions = {plat: reports[plat].get("freetype_version") for plat in platforms}
    ft_ok = all(v == args.expected_freetype for v in ft_versions.values())
    print(f"[{'MATCH' if ft_ok else 'MISMATCH'}] freetype_version (expected {args.expected_freetype}):")
    for plat, ver in ft_versions.items():
        print(f"  {plat:18s} {ver!r}")
    if not ft_ok:
        failed = True

    def check_metric(label: str, vals: dict[str, object]) -> None:
        nonlocal failed, total_checks
        total_checks += 1
        unique = set(vals.values())
        ok = len(unique) == 1 and None not in unique
        print(f"[{'MATCH' if ok else 'MISMATCH'}] {label}:")
        for plat, val in vals.items():
            print(f"  {plat:18s} {val}")
        if not ok:
            failed = True

    # Phase 3 wp-gui canvas cases (5 digests).
    cases = [
        "fallback_plain",
        "fallback_reveal",
        "type1_plain",
        "type1_reveal",
        "native_gui_smoke",
    ]
    for case in cases:
        check_metric(
            case,
            {plat: reports[plat]["cases"][case]["rgba_sha256"] for plat in platforms},
        )

    # Phase 4 scenarios (29 digests across 6 scenarios).
    all_scenarios = sorted(
        {
            name
            for plat in platforms
            for name in reports[plat].get("phase4_scenarios", {}).keys()
        }
    )
    p4_fields = ["wpd_sha256", "page_rgba_sha256", "reveal_rgba_sha256", "ps_sha256", "pdf_sha256"]
    for sname in all_scenarios:
        for field in p4_fields:
            vals = {
                plat: reports[plat].get("phase4_scenarios", {}).get(sname, {}).get(field)
                for plat in platforms
            }
            if all(v is None for v in vals.values()):
                continue
            check_metric(f"phase4:{sname}.{field}", vals)

    # Phase 5 M1-M4 (6 digests each = 24 digests).
    groups = [
        (
            "phase5_multipage",
            [
                "wpd_sha256",
                "page1_png_sha256",
                "page2_png_sha256",
                "page3_png_sha256",
                "ps_sha256",
                "pdf_sha256",
            ],
        ),
        (
            "phase5_m2",
            [
                "wpd_sha256",
                "page1_png_sha256",
                "page2_png_sha256",
                "reveal_png_sha256",
                "ps_sha256",
                "pdf_sha256",
            ],
        ),
        (
            "phase5_m3",
            [
                "wpd_sha256",
                "base14_ps_sha256",
                "base14_pdf_sha256",
                "embed_ps_sha256",
                "embed_pdf_sha256",
                "subset_pdf_sha256",
            ],
        ),
        (
            "phase5_m4",
            [
                "m1_wpd_sha256",
                "m1_png_sha256",
                "m2_wpd_sha256",
                "recorded_wcm_sha256",
                "prefs_png_sha256",
                "summary_wpd_sha256",
            ],
        ),
        (
            "phase9_m1",
            [
                "wpd_sha256",
                "page1_png_sha256",
                "draft_png_sha256",
                "twopage_png_sha256",
                "ps_sha256",
                "pdf_sha256",
            ],
        ),
        (
            "phase9_m2",
            [
                "wpd_sha256",
                "page1_png_sha256",
                "page2_png_sha256",
                "compare_wpd_sha256",
                "ps_sha256",
                "pdf_sha256",
            ],
        ),
        (
            "phase9_m3",
            [
                "wpd_sha256",
                "page1_png_sha256",
                "page2_png_sha256",
                "page3_png_sha256",
                "ps_sha256",
                "pdf_sha256",
            ],
        ),
        (
            "phase9_m4",
            [
                "merged_wpd_sha256",
                "spell_png_sha256",
                "envelope_pdf_sha256",
                "rtf_roundtrip_wpd_sha256",
                "html_roundtrip_wpd_sha256",
                "macro_m4_wpd_sha256",
            ],
        ),
    ]
    for group_key, fields in groups:
        for field in fields:
            vals = {
                plat: reports[plat].get(group_key, {}).get(field)
                for plat in platforms
            }
            check_metric(f"{group_key}.{field}", vals)

    if failed:
        print(f"PARITY CHECK FAILED ({total_checks} digest checks across {len(platforms)} platforms).", file=sys.stderr)
        return 1
    print(
        f"ALL {total_checks}/{total_checks} [MATCH] BIT-FOR-BIT "
        f"(FreeType {args.expected_freetype}) ACROSS {', '.join(platforms)}!"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
