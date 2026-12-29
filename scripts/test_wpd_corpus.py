#!/usr/bin/env python3
"""Run wp-cli stress tests across every file in reference/corpus/manifest.json."""

from __future__ import annotations

import argparse
import json
import pathlib
import subprocess
import sys
import tempfile
from typing import Dict, List

REPO_ROOT = pathlib.Path(__file__).resolve().parent.parent
CORPUS_DIR = REPO_ROOT / "reference" / "corpus"
MANIFEST_PATH = CORPUS_DIR / "manifest.json"
REPORT_PATH = CORPUS_DIR / "test_report.json"


def has_panic(returncode: int, stderr: str) -> bool:
    if returncode < 0:
        return True
    lowered = stderr.lower()
    return "panicked at" in lowered or "thread '" in lowered and "panic" in lowered


def run_cmd(cmd: List[str], timeout: int = 30) -> subprocess.CompletedProcess[str]:
    return subprocess.run(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, timeout=timeout)


def main() -> int:
    parser = argparse.ArgumentParser(description="Stress-test wp-cli against reference/corpus/.")
    parser.add_argument(
        "--wp-cli",
        default=str(REPO_ROOT / "target" / "debug" / "wp-cli"),
        help="Path to wp-cli binary",
    )
    args = parser.parse_args()

    wp_cli = pathlib.Path(args.wp_cli)
    if not wp_cli.is_file():
        print(f"Error: wp-cli binary not found at {wp_cli}. Run `cargo build -p wp-cli`.", file=sys.stderr)
        return 1
    if not MANIFEST_PATH.is_file():
        print(f"Error: manifest not found at {MANIFEST_PATH}. Run scripts/fetch_wpd_corpus.py first.", file=sys.stderr)
        return 1

    manifest = json.loads(MANIFEST_PATH.read_text())
    entries = [e for e in manifest["entries"] if e.get("decision") == "keep" and e.get("filtered_path")]

    results = []
    stats: Dict[str, Dict[str, int]] = {}

    with tempfile.TemporaryDirectory(prefix="wp_corpus_rt_") as tmpdir:
        tmp = pathlib.Path(tmpdir)
        for idx, entry in enumerate(entries):
            bucket = entry["bucket"]
            src_path = REPO_ROOT / entry["filtered_path"]
            is_fuzz = bool(entry.get("is_fuzz_regression"))
            st = stats.setdefault(
                bucket,
                {
                    "total": 0,
                    "pass": 0,
                    "byte_exact": 0,
                    "clean_reject": 0,
                    "fail_real": 0,
                    "fail_fuzz": 0,
                    "panic": 0,
                },
            )
            st["total"] += 1
            rec = {
                "sha256": entry["sha256"],
                "bucket": bucket,
                "filtered_path": entry["filtered_path"],
                "orig_name": entry["orig_name"],
                "sources": entry["sources"],
                "is_fuzz_regression": is_fuzz,
                "size": entry["size"],
            }

            try:
                if bucket in ("wp60", "wp61_81_bare"):
                    out_path = tmp / f"{idx}.wpd"
                    cp = run_cmd([str(wp_cli), "roundtrip", "--in", str(src_path), "--out", str(out_path)])
                    panicked = has_panic(cp.returncode, cp.stderr)
                    rec["returncode"] = cp.returncode
                    rec["panicked"] = panicked
                    if panicked:
                        st["panic"] += 1
                        rec["status"] = "panic"
                        rec["error"] = cp.stderr.strip()[:400]
                    elif cp.returncode == 0:
                        payload = json.loads(cp.stdout)
                        tokens_ok = bool(payload.get("reparsed_tokens_match"))
                        text_ok = bool(payload.get("reparsed_text_match"))
                        rec["input_bytes"] = payload.get("input_bytes")
                        rec["output_bytes"] = payload.get("output_bytes")
                        rec["packet_count"] = payload.get("packet_count")
                        rec["token_count"] = payload.get("token_count")
                        rec["reparsed_tokens_match"] = tokens_ok
                        rec["reparsed_text_match"] = text_ok
                        if tokens_ok and text_ok:
                            st["pass"] += 1
                            rec["status"] = "pass"
                            byte_exact = out_path.read_bytes() == src_path.read_bytes()
                            rec["byte_exact"] = byte_exact
                            if byte_exact:
                                st["byte_exact"] += 1
                        else:
                            rec["status"] = "mismatch"
                            if is_fuzz:
                                st["fail_fuzz"] += 1
                            else:
                                st["fail_real"] += 1
                    else:
                        rec["status"] = "error"
                        rec["error"] = cp.stderr.strip()[:400]
                        if is_fuzz:
                            st["fail_fuzz"] += 1
                        else:
                            st["fail_real"] += 1
                else:
                    # Non-WP6+ bare formats (OLE, WP5.x, WP4.2/Mac, encrypted): verify clean rejection / no panics.
                    cp_info = run_cmd([str(wp_cli), "info", "--wpd", str(src_path)])
                    cp_rt = run_cmd([str(wp_cli), "roundtrip", "--in", str(src_path), "--out", str(tmp / f"{idx}.wpd")])
                    panicked = has_panic(cp_info.returncode, cp_info.stderr) or has_panic(cp_rt.returncode, cp_rt.stderr)
                    rec["info_rc"] = cp_info.returncode
                    rec["roundtrip_rc"] = cp_rt.returncode
                    rec["panicked"] = panicked
                    rec["error"] = cp_rt.stderr.strip()[:300]
                    if panicked:
                        st["panic"] += 1
                        rec["status"] = "panic"
                    else:
                        st["clean_reject"] += 1
                        rec["status"] = "clean_reject"
            except subprocess.TimeoutExpired:
                rec["status"] = "timeout"
                rec["panicked"] = False
                if is_fuzz:
                    st["fail_fuzz"] += 1
                else:
                    st["fail_real"] += 1

            results.append(rec)

    report = {
        "total_tested": len(entries),
        "stats_by_bucket": dict(sorted(stats.items())),
        "results": results,
    }
    REPORT_PATH.write_text(json.dumps(report, indent=2))

    print("=== Corpus Stress-Test Summary ===")
    print(f"{'bucket':<16} {'total':>6} {'pass':>6} {'exact':>6} {'reject':>7} {'fail_r':>7} {'fail_f':>7} {'panic':>6}")
    for b, st in sorted(stats.items()):
        print(
            f"{b:<16} {st['total']:>6} {st['pass']:>6} {st['byte_exact']:>6} "
            f"{st['clean_reject']:>7} {st['fail_real']:>7} {st['fail_fuzz']:>7} {st['panic']:>6}"
        )

    failures = [r for r in results if r["status"] in ("error", "mismatch", "panic", "timeout")]
    if failures:
        print(f"\nNon-passing entries ({len(failures)}):")
        for r in failures[:40]:
            tag = "FUZZ" if r["is_fuzz_regression"] else "REAL"
            print(f"  [{tag}] {r['bucket']}/{pathlib.Path(r['filtered_path']).name} ({r['status']}): {r.get('error','')}")
        if len(failures) > 40:
            print(f"  ... (+{len(failures) - 40} more in {REPORT_PATH})")
    print(f"\nDetailed report written to: {REPORT_PATH}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
