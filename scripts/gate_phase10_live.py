#!/usr/bin/env python3
"""Phase 10 gate: live WordPerfect 8.1 opens, edits and saves wordexact's files.

For every file the genuine `xwp` runs a macro: open the file, go to the end, type a marker, save
under a new name, close. A file passes when WP saved it within the time limit, the marker is in
the saved text once, and the rest of the text is what it was. Text is read with the independent
reader of `compare_real_files.py`, not with wordexact.

Files tried:
  fixtures   tests/fixtures/*.wpd as they are
  edited     the same files after wordexact opened them, typed a word at the end and saved
  generated  new documents made with `wp-cli json`: outline, bullets and counters; notes; a table;
             styles; all of them in one document

Needs the reference setup of reference/NOTES.md (Docker, Xvfb, reference/sysroot) and a built
wp-cli. Exit code 0 when every file passes, 1 otherwise, 2 when WP cannot be run.

  python3 scripts/gate_phase10_live.py [--display 98] [--out DIR] [--only REGEX]
"""

from __future__ import annotations

import argparse
import difflib
import json
import os
import re
import shutil
import subprocess
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import compare_real_files as C  # noqa: E402

MARK = "QZXEDIT"
MACRO = """Application (A1; "WordPerfect"; Default; "US")
FileOpen ("/batch/in/{n}.wp")
PosDocBottom ()
Type ("{mark}")
FileSave ("/batch/out/{n}.wpd"; WordPerfect_60!; Yes!)
Close (No!)
"""


class Session:
    """A `wp-cli json` process; every command must succeed."""

    def __init__(self, cli: Path):
        self.p = subprocess.Popen([str(cli), "json"], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                  stderr=subprocess.PIPE, text=True)

    def send(self, **cmd) -> dict:
        self.p.stdin.write(json.dumps(cmd) + "\n")
        self.p.stdin.flush()
        line = self.p.stdout.readline()
        if not line:
            raise RuntimeError(f"wp-cli ended at {cmd}: {self.p.stderr.read()[-300:]}")
        reply = json.loads(line)
        if not reply.get("ok"):
            raise RuntimeError(f"{cmd} failed: {str(reply)[:300]}")
        return reply

    def text(self, text: str) -> None:
        self.send(cmd="insert_text", text=text)

    def enter(self) -> None:
        self.send(cmd="press_key", key="enter")

    def close(self) -> None:
        self.p.stdin.close()
        self.p.wait()


def outline(s: Session) -> None:
    s.text("Outline document")
    s.enter()
    s.send(cmd="insert_outline_define", preset="legal")
    s.send(cmd="insert_outline_item", level=1, is_bullet=False, marker="1.")
    s.text("Top item")
    s.enter()
    s.send(cmd="insert_outline_item", level=2, is_bullet=False, marker="1.1")
    s.text("Second level")
    s.enter()
    s.send(cmd="insert_bullet_item", level=1)
    s.text("Bullet entry")
    s.enter()
    s.send(cmd="define_counter", name="Fig", levels=2, method="arabic", initial=[1, 1])
    s.text("Figure ")
    s.send(cmd="insert_counter_op", name="Fig", level=1, action="increase_and_display")
    s.enter()


def notes(s: Session) -> None:
    s.text("Footnote reference")
    s.send(cmd="insert_footnote", text="First footnote.")
    s.text(" and a second")
    s.send(cmd="insert_footnote", text="Second footnote.")
    s.text(" and an endnote")
    s.send(cmd="insert_endnote", text="An endnote.")
    s.text(" tail")
    s.enter()


def table(s: Session) -> None:
    s.text("Table document")
    s.enter()
    s.send(cmd="insert_table", cols=3, rows=3, cells=["Item", "Qty", "Total", "A", "2", "", "B", "3", ""])
    s.send(cmd="move_cursor", direction="doc_end")
    s.text("After the table")
    s.enter()


def styles(s: Session) -> None:
    s.text("First heading")
    s.send(cmd="apply_style", heading_level=1)
    s.send(cmd="move_cursor", direction="doc_end")
    s.enter()
    s.text("Body text under the heading.")
    s.enter()
    s.text("Second heading")
    s.send(cmd="apply_style", heading_level=2)
    s.send(cmd="move_cursor", direction="doc_end")
    s.enter()
    s.send(cmd="toggle_attr", attr="Bold")
    s.text("Bold words")
    s.send(cmd="toggle_attr", attr="Bold")
    s.text(" and plain ones.")
    s.enter()


def combo(s: Session) -> None:
    styles(s)
    outline(s)
    notes(s)
    table(s)


GENERATED = {f.__name__: f for f in (outline, notes, table, styles, combo)}


def generate(cli: Path, name: str, dest: Path) -> None:
    s = Session(cli)
    try:
        s.send(cmd="new_doc")
        GENERATED[name](s)
        s.send(cmd="save_wpd", path=str(dest))
    finally:
        s.close()


def edit_with_wordexact(cli: Path, src: Path, dest: Path) -> None:
    s = Session(cli)
    try:
        s.send(cmd="open_wpd", path=str(src))
        s.send(cmd="move_cursor", direction="doc_end")
        s.text(" WEEDIT")
        s.send(cmd="save_wpd", path=str(dest))
    finally:
        s.close()


def wp_text(path: Path) -> str:
    return C.Wpd(path.read_bytes()).text()


def compare_text(before: str, after: str) -> dict:
    """How WP's saved text differs from the text it opened, apart from the marker."""
    out = {"mark": after.count(MARK)}
    before, after = C.squeeze(before), C.squeeze(after.replace(MARK, "", 1))
    lost, added = [], []
    for op, i1, i2, j1, j2 in difflib.SequenceMatcher(None, before, after, autojunk=False).get_opcodes():
        if op in ("delete", "replace"):
            lost.append(before[max(0, i1 - 12):i2 + 6])
        if op in ("insert", "replace"):
            added.append(after[j1:j2])
    out["equal"] = not lost and not added
    out["lost"] = lost[:5]
    # WP writes the number of a note into the text; older wordexact files leave it out.
    out["only_digits_added"] = not lost and bool(added) and all(a.strip().isdigit() for a in added)
    out["added"] = added[:5]
    return out


def run_macro(wp: C.Xwp, cli: Path, batch: Path, source: str, wait_for: Path, stall: float) -> tuple[str, float]:
    """Play `source` in a fresh xwp and wait until `wait_for` exists."""
    (batch / "m.src").write_text(source)
    subprocess.run([str(cli), "encode-macro", "--src", str(batch / "m.src"), "--out", str(batch / "m.wcm")],
                   check=True, capture_output=True)
    wp.docker(f"cp /batch/m.wcm /work/m.wcm; exec setarch x86_64 -R /usr/lib/wp8/wpbin/xwp "
              f"-display :{wp.display} -macro /work/m.wcm", detach=True)
    start = time.monotonic()
    status = "stalled"
    while time.monotonic() - start < stall:
        if wait_for.is_file() and wait_for.stat().st_size > 16:
            time.sleep(0.5)  # xwp writes the file in one go; let it finish
            status = "ok"
            break
        if not wp.alive():
            status = "crashed"
            break
        time.sleep(0.2)
    return status, round(time.monotonic() - start, 1)


def prepare_batch(batch: Path) -> None:
    shutil.rmtree(batch, ignore_errors=True)
    for d in ("in", "out"):
        (batch / d).mkdir(parents=True)
    os.chmod(batch / "out", 0o777)


def default_cli() -> Path:
    """The build made last."""
    made = [C.REPO_ROOT / "target" / kind / "wp-cli" for kind in ("release", "debug")]
    return max(made, key=lambda cli: cli.stat().st_mtime if cli.is_file() else 0)


def collect(cli: Path, out: Path, only: str | None) -> list[tuple[str, Path]]:
    """The files to try, as (label, path)."""
    files = [(f"fixture/{p.name}", p) for p in sorted((C.REPO_ROOT / "tests" / "fixtures").glob("*.wpd"))]
    made = out / "made"
    made.mkdir(parents=True, exist_ok=True)
    for label, src in list(files):
        dest = made / f"edited_{src.name}"
        edit_with_wordexact(cli, src, dest)
        files.append((f"edited/{src.name}", dest))
    for name in GENERATED:
        dest = made / f"generated_{name}.wpd"
        generate(cli, name, dest)
        files.append((f"generated/{name}.wpd", dest))
    return [f for f in files if not only or re.search(only, f[0])]


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--display", type=int, default=98, help="free X display number for Xvfb")
    ap.add_argument("--out", type=Path, default=C.REF / "gate_phase10", help="directory for WP's files and the report")
    ap.add_argument("--wp-cli", type=Path, default=default_cli())
    ap.add_argument("--stall", type=float, default=40, help="seconds to wait for WP's saved file")
    ap.add_argument("--only", help="regular expression on the labels, e.g. '^generated/'")
    ap.add_argument("--name", default=f"wordexact_gate10_{os.getpid()}", help="name of the Docker container")
    args = ap.parse_args()
    if not (C.SYSROOT / "usr/lib/wp8/wpbin/xwp").is_file() or not shutil.which("docker") or not shutil.which("Xvfb"):
        print("gate: WP 8.1, Docker or Xvfb is missing; see reference/NOTES.md", file=sys.stderr)
        return 2
    out = args.out.resolve()
    out.mkdir(parents=True, exist_ok=True)
    cli = args.wp_cli.resolve()
    files = collect(cli, out, args.only)
    batch = out / "batch"
    prepare_batch(batch)
    results = []
    with C.Xwp(args.display, batch) as wp:
        wp.name = args.name
        for n, (label, path) in enumerate(files, 1):
            shutil.copyfile(path, batch / "in" / f"{n}.wp")
            saved = batch / "out" / f"{n}.wpd"
            status, secs = run_macro(wp, cli, batch, MACRO.format(n=n, mark=MARK), saved, args.stall)
            r = {"file": label, "status": status, "secs": secs}
            if status == "ok":
                kept = out / "wp_saved" / label.replace("/", "_")
                kept.parent.mkdir(exist_ok=True)
                shutil.copyfile(saved, kept)
                try:
                    r.update(compare_text(wp_text(path), wp_text(saved)))
                except Exception as e:  # an unreadable file is a failure, not a crash of the gate
                    r["error"] = repr(e)
            else:
                wp.shot(out / f"{n}_{status}.png")
            r["pass"] = status == "ok" and r.get("mark") == 1 and (r.get("equal") or r.get("only_digits_added", False))
            wp.stop()
            results.append(r)
            note = "" if r.get("equal") else " note digits added" if r.get("only_digits_added") else f" {r}"
            print(f"{'PASS' if r['pass'] else 'FAIL'} {label} ({status}, {secs} s){note}", flush=True)
    passed = sum(r["pass"] for r in results)
    summary = {
        "files": len(results),
        "passed": passed,
        "saved_by_wp": sum(r["status"] == "ok" for r in results),
        "text_equal": sum(bool(r.get("equal")) for r in results),
        "only_note_digits_added": sum(bool(r.get("only_digits_added")) for r in results),
    }
    (out / "report.json").write_text(json.dumps({"summary": summary, "results": results}, indent=1))
    print(json.dumps(summary))
    return 0 if results and passed == len(results) else 1


if __name__ == "__main__":
    sys.exit(main())
