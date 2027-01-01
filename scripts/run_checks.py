#!/usr/bin/env python3
"""Run every test binary and every offline suite, several at a time.

`cargo test --workspace` runs one test binary after the other, and the offline suites are usually
run by hand one by one. They do not depend on each other, so this runs them side by side (each
offline suite in an output directory of its own) and prints one line for each. Nothing is left out:
the test binaries come from cargo's own list, and doc tests run too.

  python3 scripts/run_checks.py                 # tests and offline suites
  python3 scripts/run_checks.py tests           # only the tests
  python3 scripts/run_checks.py suites --jobs 2
"""

from __future__ import annotations

import argparse
import json
import os
import re
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SUITES = ("phase4_replay", "phase5_multipage", "phase5_m2", "phase5_m3", "phase5_m4",
          "phase9_m1", "phase9_m2", "phase9_m3", "phase9_m4")


def test_binaries() -> list[tuple[str, list[str], Path]]:
    got = subprocess.run(["cargo", "test", "--workspace", "--no-run", "--message-format=json-render-diagnostics"],
                         cwd=ROOT, stdout=subprocess.PIPE, text=True)
    if got.returncode:
        sys.exit("the tests do not build")
    jobs = []
    for line in got.stdout.splitlines():
        m = json.loads(line)
        if m.get("reason") == "compiler-artifact" and m.get("executable") and m["profile"]["test"]:
            crate = Path(m["manifest_path"]).parent
            jobs.append((f"{crate.name}/{m['target']['name']}", [m["executable"]], crate))
    return jobs


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("what", nargs="?", choices=("all", "tests", "suites"), default="all")
    ap.add_argument("--jobs", type=int, default=max(2, (os.cpu_count() or 2)))
    ap.add_argument("--logs", type=Path, default=ROOT / "target/checks", help="directory for the output of each part")
    args = ap.parse_args()
    started = time.monotonic()
    jobs: list[tuple[str, list[str], Path]] = []
    if args.what != "suites":
        jobs += test_binaries()
        jobs.append(("doc tests", ["cargo", "test", "--workspace", "--doc"], ROOT))
    if args.what != "tests":
        subprocess.run(["cargo", "build", "--workspace"], cwd=ROOT, check=True)
        jobs += [(f"suite {s}", [sys.executable, f"scripts/diff_{s}.py", "--wp-cli-only"], ROOT) for s in SUITES]
    args.logs.mkdir(parents=True, exist_ok=True)

    def run(job: tuple[str, list[str], Path]):
        name, cmd, cwd = job
        t = time.monotonic()
        got = subprocess.run(cmd, cwd=cwd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace")
        log = args.logs / (re.sub(r"\W+", "_", name) + ".log")
        log.write_text(got.stdout)
        passed = sum(int(n) for n in re.findall(r"^test result: .*? (\d+) passed", got.stdout, flags=re.M))
        failed = sum(int(n) for n in re.findall(r"^test result: .*? (\d+) failed", got.stdout, flags=re.M))
        took = time.monotonic() - t
        if got.returncode or took > 20:
            print(f"{'FAILED' if got.returncode else 'ok    '} {name} ({took:.0f} s) {log}", flush=True)
        return got.returncode, passed, failed

    with ThreadPoolExecutor(args.jobs) as pool:
        results = list(pool.map(run, jobs))
    bad = sum(1 for r in results if r[0])
    print(f"{len(jobs)} parts, {bad} failed; {sum(r[1] for r in results)} tests passed, "
          f"{sum(r[2] for r in results)} failed; {time.monotonic() - started:.0f} s")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
