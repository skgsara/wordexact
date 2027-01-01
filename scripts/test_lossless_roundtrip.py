#!/usr/bin/env python3
"""Check that real WordPerfect 6-8 files survive opening and saving byte for byte.

For every file: save without edits, insert a character in the middle and delete it again (both
must give the original bytes), and insert a word (only the word and the file size may differ).
Nothing is checked, and the exit status is 0, when `reference/` is not set up.
"""

from __future__ import annotations

import argparse
import json
import pathlib
import subprocess
import sys
import tempfile

REPO_ROOT = pathlib.Path(__file__).resolve().parent.parent
CORPUS = [REPO_ROOT / "reference/corpus/filtered" / d for d in ("wp60", "wp61_81_bare")]
SHIPPED = REPO_ROOT / "reference/sysroot/usr/lib/wp8"
WORD = "wordexact"


def is_document(path: pathlib.Path) -> bool:
    """An unencrypted WP 6-8 document with the usual prefix (not a macro, printer or help file)."""
    with path.open("rb") as f:
        head = f.read(16)
    return len(head) == 16 and head[:4] == b"\xffWPC" and head[8:11] == b"\x01\x0a\x02" and head[12:16] == b"\0\0\0\x02"


def find_files(everything: bool) -> list[pathlib.Path]:
    """The 148 files of the 2026-12-30 audit, or every document shipped with WP 8.1 as well."""
    folders = CORPUS + ([SHIPPED] if everything else [SHIPPED / "wpexpdocs/us", SHIPPED / "samples"])
    files = [p for d in folders if d.is_dir() for p in d.rglob("*")]
    return sorted(p for p in files if p.is_file() and not p.is_symlink() and is_document(p))


def u32(data: bytes, at: int) -> int:
    return int.from_bytes(data[at : at + 4], "little")


def session(cli: pathlib.Path, commands: list[dict]) -> list[dict]:
    text = "".join(json.dumps(c) + "\n" for c in commands)
    run = subprocess.run([str(cli), "json"], input=text, capture_output=True, text=True, encoding="utf-8", timeout=300)
    if run.returncode != 0:
        raise RuntimeError((run.stderr or run.stdout).strip()[-300:])
    return [json.loads(line) for line in run.stdout.splitlines()]


def word_bytes(document: bytes) -> bytes:
    """The inserted word as it must be stored. In a file that brings a table of characters (packet
    type 0x06) the bytes of ASCII letters stand for others, so WP 8.1 only shows the word if its
    letters are written as characters of set 0."""
    at = int.from_bytes(document[14:16], "little")
    count = int.from_bytes(document[at + 2 : at + 4], "little")
    if any(document[at + 14 * i + 1] == 0x06 for i in range(1, count)):
        return b"".join(bytes([0xF0, c, 0, 0xF0]) for c in WORD.encode())
    return WORD.encode()


def only_word_inserted(old: bytes, new: bytes) -> bool:
    word = word_bytes(old)
    size = len(word)
    area = u32(old, 4)
    at = new.find(word, area)
    if at >= 0 and len(new) < len(old) + size:
        old = old[:area] + without_stored_text(old[area:], at - area)
        old = old[:20] + len(old).to_bytes(4, "little") + old[24:]
    if len(new) != len(old) + size or u32(new, 20) != u32(old, 20) + size:
        return False
    if new[:20] != old[:20] or new[24:area] != old[24:area]:
        return False
    a, b = old[area:], new[area:]
    at = b.find(word)
    while at >= 0:
        if b[:at] == a[:at] and b[at + size :] == a[at:]:
            return True
        at = b.find(word, at + 1)
    return False


def without_stored_text(area: bytes, at: int) -> bytes:
    """`area` without the text that the table cell before `at` repeats in its own code.

    A cell holds its text or value once more, behind gate 81, and the number in it behind gate 89.
    WP 8.1 takes both out when somebody types in the cell, and so does wordexact (checked with
    `kalend_b.wpt` in live WP, docs/re/41).
    """
    start = max(area.rfind(b"\xd0\x0a", 0, at), area.rfind(b"\xd0\x0b", 0, at))
    if area[max(0, start - 5) : start - 3] == b"\xf1\x00":  # deleted, and kept for Undo
        start = max(area.rfind(b"\xd0\x0a", 0, start), area.rfind(b"\xd0\x0b", 0, start))
    if start < 0:
        return area
    size = int.from_bytes(area[start + 2 : start + 4], "little")
    code = area[start : start + size]
    a, b = code.find(b"\x81", 20), code.find(b"\x89", 20)
    if a < 0 or b < 0:
        return area
    text = int.from_bytes(code[a + 1 : a + 3], "little")
    if text < 2 or code[a + text - 1 : a + text] != b"\x81" or code[b + 10 : b + 11] != b"\x89":
        return area
    gone = text + 11
    new = bytearray(code[:a] + code[a + text : b] + code[b + 11 :])
    # The size stands at both ends, and that of the inner part behind the packet numbers.
    inner = 6 + 2 * code[5] if code[4] & 0x80 else 5
    for o in (2, inner, len(new) - 4):
        new[o : o + 2] = (int.from_bytes(new[o : o + 2], "little") - gone).to_bytes(2, "little")
    return area[:start] + bytes(new) + area[start + size :]


def check(cli: pathlib.Path, path: pathlib.Path, work: pathlib.Path) -> list[str]:
    if not is_document(path):
        return ["not a finished WP 6-8 document"]
    old = path.read_bytes()
    out = {k: work / f"{k}.wpd" for k in ("same", "undone", "word")}
    opened = {"cmd": "open_wpd", "path": str(path)}
    try:
        count = session(cli, [opened])[0]["token_count"]
        middle = {"cmd": "set_cursor", "pos": count // 2}
        session(cli, [opened, {"cmd": "save_wpd", "path": str(out["same"])}, middle,
                      {"cmd": "insert_text", "text": "x"}, {"cmd": "delete_backward"},
                      {"cmd": "save_wpd", "path": str(out["undone"])},
                      # A file saved straight after a letter lacks the end mark of centred text, as
                      # WP's does; the next cursor key brings it back (docs/re/18).
                      {"cmd": "insert_text", "text": WORD}, {"cmd": "move_cursor", "direction": "left"},
                      {"cmd": "save_wpd", "path": str(out["word"])}])
    except (RuntimeError, KeyError, subprocess.TimeoutExpired) as e:
        return [f"error: {e}"]
    problems = [f"{k}: bytes differ" for k in ("same", "undone") if out[k].read_bytes() != old]
    if not only_word_inserted(old, out["word"].read_bytes()):
        problems.append("word: more than the inserted word differs")
    return problems


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--wp-cli", type=pathlib.Path, help="wp-cli binary (default: target/release, then debug)")
    parser.add_argument("--all", action="store_true", help="also check all other documents shipped with WP 8.1")
    parser.add_argument("files", nargs="*", type=pathlib.Path, help="check these files instead")
    args = parser.parse_args()

    files = args.files or find_files(args.all)
    if not files:
        print("SKIP: no WordPerfect files under reference/ (see reference/NOTES.md)")
        return 0
    exe = "wp-cli.exe" if sys.platform == "win32" else "wp-cli"
    candidates = [args.wp_cli] if args.wp_cli else [REPO_ROOT / "target" / d / exe for d in ("release", "debug")]
    cli = next((c for c in candidates if c.is_file()), None)
    if cli is None:
        print("wp-cli not found; run `cargo build --release -p wp-cli`", file=sys.stderr)
        return 2

    failed = 0
    with tempfile.TemporaryDirectory() as tmp:
        for path in files:
            problems = check(cli, path.resolve(), pathlib.Path(tmp))
            if problems:
                failed += 1
                print(f"FAIL {path}: {'; '.join(problems)}")
    print(f"{len(files) - failed}/{len(files)} files unchanged after saving, after an undone edit, and around a new word")
    return 1 if failed else 0


if __name__ == "__main__":
    raise SystemExit(main())
