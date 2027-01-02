#!/usr/bin/env python3
"""Play small PerfectScript macros in live WordPerfect 8.1 and show the codes WP saves.

The input file holds cases, each a line `== name` followed by macro lines. Every case starts
in a new empty document (or in the file named by a line `open PATH`) and is saved as a WP 6-8
file. All cases run in one xwp session; if one stops WP, a picture is kept, WP is started again
and the next case follows. The same macro is played with `wp-cli play-macro` when `--ours` is
given, and the two lists of codes are compared.

  python3 scripts/wp_code_probe.py --display 100 --name NAME --out DIR cases.txt [--ours] [--full]

A case name that ends in `!` is not closed by WP (for macros that leave another window).
Text that WP keeps for its own undo (between F1 00 and F1 01) and its marks for proofreading
(D4 5F) are left out; `--undo` shows them.
Needs the reference set-up of reference/NOTES.md, Docker, Xvfb and a built wp-cli.
"""

from __future__ import annotations

import argparse
import os
import re
import shutil
import subprocess
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import compare_real_files as C  # noqa: E402
import gate_phase10_live as G  # noqa: E402

HEAD = 'Application (A1; "WordPerfect"; Default; "US")\n'


def pieces(s: bytes):
    """Every code of a text area as its bytes."""
    i, n = 0, len(s)
    while i < n:
        b = s[i]
        size = 1 if b < 0xD0 else C.FIXED_LEN.get(b, 1) if b >= 0xF0 else C.u16(s, i + 2)
        if b >= 0xD0 and (size < 2 or i + size > n):
            size = n - i
        yield s[i:i + size]
        i += size


def area(data: bytes) -> bytes:
    """The text area, without bookmarks that WP has deleted: it marks their packet (09, flag 80) and
    takes the code away when it lays the text out the next time."""
    start, end = C.u32(data, 4), C.u32(data, 20)
    text = data[start:end if start <= end <= len(data) else len(data)]
    marks = {k: body[2] for k, kind, body in packets(data) if kind == 9 and len(body) > 2}
    # 88 with C8 is the start of a bookmark with an end.
    dead = {k for k, flags in marks.items() if flags & 0x80}
    if dead and not any(flags & 0xC0 == 0xC0 for flags in marks.values()):
        text = b"".join(p for p in pieces(text) if not (p[:2] == b"\xd4\x25" and len(p) > 7 and C.u16(p, 6) in dead))
    return text


def show(s: bytes, full: bool = False, undo: bool = False) -> str:
    """Codes of a text area in one line: text as it is, `|` for a hard return, `<..>` for codes."""
    out, depth = [], 0
    for p in pieces(s):
        b = p[0]
        if b == 0xF1 and p[1] in (0, 1) and not undo:
            depth = max(0, depth + (1 if p[1] == 0 else -1))
            continue
        if depth or (b == 0xF1 and not undo):
            continue
        if p[:2] == b"\xd4\x5f" and not undo:  # a mark of WP's proofreading
            continue
        if 0x21 <= b < 0x7F:
            out.append(chr(b))
        elif b == 0x80:
            out.append("_")
        elif b == 0xCC:
            out.append("|")
        elif b < 0xD0:
            out.append(f"<{b:02X}>")
        elif b >= 0xF0 or full:
            out.append("<" + p.hex(" ").upper() + ">")
        else:
            out.append(f"<{b:02X} {p[1]:02X}>")
    return "".join(out)


def alike(a: str, b: str) -> bool:
    """Equal but for what WP does by itself: a capital at the start of a sentence, line ends of its own (CF, D0 01;
    B9 behind a border; B0 for lines beside a box; E2, the places its formatter notes, note 23), the long form of a line end (D0 04 for CC, both a Hard Return;
    05 and 06 where a column or page ends with it), the short forms of row, cell and table end (C5, C6, BF) and the marks of its spelling check (9B, 9C, A2, A3, BC), 9A in front of text from a file. Its QuickCorrect also bends quotation marks, and it writes automatic
    dates anew when it opens a file."""
    def plain(t: str) -> str:
        t = re.sub(r"<8C><88>(?=<D0 04)", "", t).replace("<8C>", "")
        t = re.sub(r"<(9A|9B|9C|A2|A3|BC|B9|B0|E2 [^>]*)>", "", t)
        t = re.sub(r"<F0 1[CD] 04 F0>", "'", re.sub(r"<F0 (1F|20) 04 F0>", '"', t))
        t = re.sub(r"(<D4 20[^>]*>).*?(?=<D4 21)", r"\1", t)
        t = re.sub(r"<DD 08[^>]*>(<[^>]*>)*<DD 09[^>]*>$", "", t)  # WP closes the last style only when it needs to
        t = re.sub(r"<D0 0[456][^>]*>", "|", t)
        t = re.sub(r"<CF>|<D0 01[^>]*>", "_", t)
        t = re.sub(r"<D0 (0A|0B|11)[^>]*>", lambda m: {"0A": "<C6>", "0B": "<C5>", "11": "<BF>"}[m[1]], t)
        return re.sub(r"<[^>]*>|[^<]", lambda m: m[0] if m[0][0] == "<" else m[0].lower(), t)
    return plain(a) == plain(b)


def packets(data: bytes) -> list[tuple[int, int, bytes]]:
    index = C.u16(data, 14) or 16
    out = []
    for k in range(1, C.u16(data, index + 2)):
        o = index + 14 * k
        size, at = C.u32(data, o + 6), C.u32(data, o + 10)
        out.append((k, data[o + 1], data[at:at + size]))
    return out


def read_cases(text: str) -> list[tuple[str, str | None, str]]:
    out = []
    for part in re.split(r"(?m)^== *", text)[1:]:
        name, _, body = part.partition("\n")
        source = None
        m = re.match(r"open (\S+)\n", body)
        if m:
            source, body = m[1], body[m.end():]
        out.append((name.strip(), source, body.strip("\n")))
    return out


def compiler_error(display: int) -> bool:
    """WP compiles all cases as one macro; an unknown command stops every one of them."""
    return bool(subprocess.run(["xdotool", "search", "--onlyvisible", "--name", "^Macro Compiler Error$"],
                               env=dict(os.environ, DISPLAY=f":{display}"), capture_output=True).stdout)


def run(cases, display: int, name: str, out: Path, cli: Path, stall: float, extra: list[Path] = ()) -> dict[str, bytes | None]:
    batch = out / "batch"
    G.prepare_batch(batch)
    for f in extra:
        shutil.copyfile(f, batch / "in" / f.name)
    found: dict[str, bytes | None] = {}
    names = [c[0] for c in cases]
    for k, (_, source, _) in enumerate(cases, 1):
        if source:
            shutil.copyfile(source, batch / "in" / f"{k}.wp")
    with C.Xwp(display, batch) as wp:
        wp.name = name
        first = 1
        while first <= len(cases):
            source, stop = HEAD, min(len(cases), first + 24)  # xwp ends by itself when a macro is too long
            for k in range(first, stop + 1):
                label, file, body = cases[k - 1]
                source += f'FileOpen ("/batch/in/{k}.wp")\n' if file else "FileNew ()\n"
                source += f'{body}\nSelectOff ()\nFileSave ("/batch/out/{k}.wpd"; WordPerfect_60!; Yes!)\n'
                source += "" if label.endswith("!") else "Close (No!)\n"
            (batch / "m.src").write_text(source)
            done = subprocess.run([str(cli), "encode-macro", "--src", str(batch / "m.src"),
                                   "--out", str(batch / "m.wcm")], capture_output=True, text=True)
            if done.returncode:
                sys.exit(f"encode-macro: {done.stderr}")
            wp.docker(f"cp /batch/m.wcm /work/m.wcm; exec setarch x86_64 -R /usr/lib/wp8/wpbin/xwp "
                      f"-display :{display} -macro /work/m.wcm", detach=True)
            last, began = time.monotonic(), first
            while first <= stop:
                saved = batch / "out" / f"{first}.wpd"
                if saved.is_file() and saved.stat().st_size > 16:
                    time.sleep(0.25)
                    found[names[first - 1]] = saved.read_bytes()
                    first, last = first + 1, time.monotonic()
                    continue
                if compiler_error(display):
                    time.sleep(1.5)  # another message can stand in front of it
                    wp.shot(out / "compile.png")
                    sys.exit(f"WP cannot compile the macro, see {out}/compile.png")
                allowed = stall + (10 if first == began else 0)
                if not wp.alive() or time.monotonic() - last > allowed:
                    wp.shot(out / f"stall_{first}.png")
                    found[names[first - 1]] = None
                    print(f"-- {names[first - 1]}: WP stopped, see {out}/stall_{first}.png", file=sys.stderr)
                    first += 1
                    break
                time.sleep(0.1)
            wp.stop()
    return found


def ours(cases, out: Path, cli: Path) -> dict[str, bytes | None]:
    found = {}
    for k, (label, source, body) in enumerate(cases, 1):
        src, dest = out / f"ours_{k}.src", out / f"ours_{k}.wpd"
        src.write_text(HEAD + body + "\n")
        dest.unlink(missing_ok=True)
        cmd = [str(cli), "play-macro", "--macro", str(src), "--out", str(dest)]
        got = subprocess.run(cmd + (["--in", source] if source else []), capture_output=True, text=True)
        found[label] = dest.read_bytes() if dest.is_file() else None
        if got.returncode:
            print(f"-- {label}: {got.stderr.strip()[-200:]}", file=sys.stderr)
    return found


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("cases", type=Path)
    ap.add_argument("--display", type=int, required=True)
    ap.add_argument("--name", default="wp_code_probe")
    ap.add_argument("--out", type=Path, required=True)
    ap.add_argument("--stall", type=float, default=15)
    ap.add_argument("--extra", type=Path, nargs="*", default=[], help="files the macros find in /batch/in")
    ap.add_argument("--only", help="regular expression on the case names")
    ap.add_argument("--ours", action="store_true")
    ap.add_argument("--full", action="store_true", help="all bytes of every code")
    ap.add_argument("--packets", action="store_true")
    ap.add_argument("--undo", action="store_true")
    ap.add_argument("--wp-cli", type=Path, default=G.default_cli())
    a = ap.parse_args()
    out = a.out.resolve()
    out.mkdir(parents=True, exist_ok=True)
    cli = a.wp_cli.resolve()
    cases = [c for c in read_cases(a.cases.read_text()) if not a.only or re.search(a.only, c[0])]
    got = run(cases, a.display, a.name, out, cli, a.stall, a.extra)
    mine = ours(cases, out, cli) if a.ours else {}
    equal = 0
    for label, _, _ in cases:
        data = got.get(label)
        line = show(area(data), a.full, a.undo) if data else "(not saved)"
        print(f"{label:24} WP   {line}")
        if data:
            (out / f"{label.rstrip('!')}.wpd").write_bytes(data)
        if a.packets and data:
            for k, kind, body in packets(data):
                print(f"{'':24}   {k:2} {kind:02X} {body[:160].hex(' ')}")
        if a.ours:
            our = mine.get(label)
            text = show(area(our), a.full, a.undo) if our else "(not saved)"
            same = alike(text, line)
            equal += same
            print(f"{'':24} ours {'(same)' if same else text}")
    if a.ours:
        print(f"{equal} of {len(cases)} cases have the same codes")
    return 0


if __name__ == "__main__":
    sys.exit(main())
