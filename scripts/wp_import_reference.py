#!/usr/bin/env python3
"""What WP 8.1 makes of a file in another format: the WP file it gets, and its page count.

  python3 scripts/wp_import_reference.py a.doc b.rtf --out DIR --display 130 --name NAME
  python3 scripts/wp_import_reference.py a.doc --out DIR --compare      # next to wordexact's own import

WP converts Word 97 files with separate programs (`cv_mscom`, `inww8`, `outwp6`), which fail on a
kernel of today for two reasons. Their heap starts at the end of a page now, which libc5 does not
expect, and the children get random addresses because the loader of libc5 switches the setting of
`setarch -R` off again. So the script gives the container copies whose zeroed data ends at a page,
started through `setarch -R`. The copies stay in the gitignored `reference/files_work/`.

WP's filter for Word 97 takes only files laid out as Word 97 laid them out. LibreOffice's are not:
`word97()` moves the text to offset 0x400 and leaves the character properties for Asian and complex
scripts out of the styles. Files that do not come from LibreOffice are passed on as they are.
"""
from __future__ import annotations

import argparse
import difflib
import json
import os
import re
import shutil
import struct
import subprocess
import sys
import tempfile
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import compare_real_files as C  # noqa: E402

WORK = C.REPO_ROOT / "reference" / "files_work"
FILTERS = ("cv_mscom inww8 inww6 inww iniw infr infr5 inax4 inil4 inil5 inwp5 inwp6 "
           "outwp5 outwp6 outww outww6 outax4 outfr outfr5 outil outil5").split()


# ------------------------------------------------------------ Word files of LibreOffice


class Ole:
    """As much of a compound file as is needed to change streams in place."""

    def __init__(self, data: bytes):
        u = struct.unpack_from
        self.d = bytearray(data)
        self.sector, self.mini_sector = 1 << u("<H", data, 30)[0], 1 << u("<H", data, 32)[0]
        self.cut = u("<I", data, 56)[0]
        per = self.sector // 4
        fat = [x for x in u("<109I", data, 76) if x < 0xFFFFFFF0][:u("<I", data, 44)[0]]
        self.fat = [x for f in fat for x in u(f"<{per}I", data, (f + 1) * self.sector)]
        self.mini = []
        if u("<I", data, 64)[0]:
            self.mini = [x for c in self.chain(u("<I", data, 60)[0]) for x in u(f"<{per}I", data, (c + 1) * self.sector)]
        self.dir, self.entry = {}, {}
        for c in self.chain(u("<I", data, 48)[0]):
            for o in range((c + 1) * self.sector, (c + 2) * self.sector, 128):
                n = u("<H", data, o + 64)[0]
                if n:
                    name = data[o:o + n - 2].decode("utf-16le")
                    self.dir[name], self.entry[name] = u("<II", data, o + 116), o
        self.root = self.chain(self.dir["Root Entry"][0])

    def chain(self, c: int, table: list[int] | None = None) -> list[int]:
        out, table = [], table or self.fat
        while c < 0xFFFFFFF0:
            out.append(c)
            c = table[c]
        return out

    def places(self, name: str):
        first, n = self.dir[name]
        if n >= self.cut:
            return [((c + 1) * self.sector, self.sector) for c in self.chain(first)], n
        out = []
        for c in self.chain(first, self.mini):
            a = c * self.mini_sector
            out.append(((self.root[a // self.sector] + 1) * self.sector + a % self.sector, self.mini_sector))
        return out, n

    def get(self, name: str) -> bytearray:
        places, n = self.places(name)
        return bytearray(b"".join(self.d[a:a + k] for a, k in places)[:n])

    def put(self, name: str, value: bytes) -> None:
        places, n = self.places(name)
        if len(value) >= self.cut or n < self.cut:  # else it would have to move to the small sectors
            struct.pack_into("<I", self.d, self.entry[name] + 120, len(value))
        value = bytes(value) + bytes(n - len(value))
        for a, k in places:
            part, value = value[:k], value[k:]
            self.d[a:a + len(part)] = part


ASIAN_AND_COMPLEX = {0x4A5E, 0x4A61, 0x485F, 0x4A50, 0x486E, 0x4874, 0x085C, 0x085D, 0x4873, 0x484B}
OPERAND = {0: 1, 1: 1, 2: 2, 3: 4, 4: 2, 5: 2, 7: 3}


def sprms(b: bytes):
    i = 0
    while i + 2 < len(b):
        op = b[i] | b[i + 1] << 8
        n = b[i + 2] + 1 if op >> 13 == 6 else OPERAND[op >> 13]
        yield op, b[i:i + 2 + n]
        i += 2 + n


def word97(data: bytes) -> bytes:
    """A LibreOffice `.doc` in the layout of Word 97; anything else unchanged."""
    if data[:4] != b"\xd0\xcf\x11\xe0":
        return data
    ole = Ole(data)
    if "WordDocument" not in ole.dir:
        return data
    w = ole.get("WordDocument")
    u16 = lambda b, o: struct.unpack_from("<H", b, o)[0]  # noqa: E731
    u32 = lambda b, o: struct.unpack_from("<I", b, o)[0]  # noqa: E731
    if u32(w, 24) != 0x800:
        return data
    table = "1Table" if w[11] & 2 else "0Table"
    t = ole.get(table)

    def add(b, o, n, d):
        for k in range(n):
            struct.pack_into("<I", b, o + 4 * k, u32(b, o + 4 * k) + d)

    # The styles.
    count, base, p = u16(t, 2), u16(t, 4), 2 + u16(t, 0)
    for _ in range(count):
        n = u16(t, p)
        p += 2
        if n:
            s = t[p:p + n]
            q = base + 2 + 2 * u16(s, base) + 2
            out, last = bytearray(s[:q]), (s[4] & 15) - 1
            for x in range(last + 1):
                q += q & 1
                out += bytes(len(out) & 1)
                size = u16(s, q)
                props = bytes(s[q + 2:q + 2 + size])
                q += 2 + size
                if x == last:
                    props = b"".join(v for op, v in sprms(props) if op not in ASIAN_AND_COMPLEX)
                out += struct.pack("<H", len(props)) + props
            t[p:p + n] = out + bytes(n - len(out))
        p += n
    # Everything that stands 0x800 bytes from the start moves to 0x400.
    at = lambda i: (u32(w, 154 + 8 * i), u32(w, 158 + 8 * i))  # noqa: E731
    for i in (12, 13):  # pages of character and paragraph properties
        f, size = at(i)
        n = (size - 4) // 8
        add(t, f, n + 1, -0x400)
        for k in range(n):
            page = u32(t, f + 4 * (n + 1) + 4 * k)
            add(w, page * 512, w[page * 512 + 511] + 1, -0x400)
            add(t, f + 4 * (n + 1) + 4 * k, 1, -2)
    f, size = at(6)  # sections
    n = (size - 4) // 16
    for k in range(n):
        o = f + 4 * (n + 1) + 12 * k + 2
        if u32(t, o) != 0xFFFFFFFF:
            add(t, o, 1, -0x400)
    p = at(33)[0]  # pieces
    while t[p] == 1:
        p += 3 + u16(t, p + 1)
    n = (u32(t, p + 1) - 4) // 12
    for k in range(n):
        o = p + 5 + 4 * (n + 1) + 8 * k + 2
        add(t, o, 1, -0x800 if u32(t, o) & 0x40000000 else -0x400)
    add(w, 24, 2, -0x400)
    struct.pack_into("<I", w, 64, len(w) - 0x400)
    w[2:4] = b"\xC1\0"
    struct.pack_into("<H", w, 152, 93)
    w[154 + 93 * 8:0x400] = bytes(0x400 - 154 - 93 * 8)
    del w[0x400:0x800]
    ole.put("WordDocument", w)
    ole.put(table, t)
    return bytes(ole.d)


# ------------------------------------------------------------------------- WP


def prepare_filters() -> Path:
    """Copies of WP's conversion programs that run on a kernel of today, and scripts that start them."""
    real, wrap = WORK / "filters" / "real", WORK / "filters" / "wrap"
    for d in (real, wrap):
        d.mkdir(parents=True, exist_ok=True)
    for name in FILTERS:
        source = C.SYSROOT / "usr/lib/wp8/shbin10" / name
        if not source.is_file() or (wrap / name).is_file():
            continue
        d = bytearray(source.read_bytes())
        at, n = struct.unpack_from("<I", d, 28)[0], struct.unpack_from("<H", d, 44)[0]
        loads = [at + 32 * i for i in range(n) if struct.unpack_from("<I", d, at + 32 * i)[0] == 1]
        last = max(loads, key=lambda o: struct.unpack_from("<I", d, o + 8)[0])
        address, size = struct.unpack_from("<I", d, last + 8)[0], struct.unpack_from("<I", d, last + 20)[0]
        struct.pack_into("<I", d, last + 20, ((address + size + 4095) & ~4095) - address)
        (real / name).write_bytes(d)
        (real / name).chmod(0o755)
        (wrap / name).write_text(f'#!/bin/sh\nexec setarch x86_64 -R /real/{name} "$@"\n')
        (wrap / name).chmod(0o755)
    return WORK / "filters"


class Converting(C.Xwp):
    """An xwp whose conversion programs work."""

    def __init__(self, display: int, batch: Path):
        super().__init__(display, batch)
        filters, s = prepare_filters().resolve(), C.SYSROOT.resolve()
        self.mounts = ["-v", f"{filters}/real:/real:ro"]
        for f in sorted((filters / "wrap").iterdir()):
            self.mounts += ["-v", f"{f}:/usr/lib/wp8/shbin10/{f.name}:ro"]
        for lib in ("libc.so.5", "libm.so.5"):
            self.mounts += ["-v", f"{s}/usr/lib/wp8/wpbin/{lib}:/lib/{lib}:ro"]

    def choose_format(self) -> bool:
        """Answer the Convert File dialog with the format WP proposes."""
        env = dict(os.environ, DISPLAY=f":{self.display}")

        def xdo(*args: str) -> str:
            return subprocess.run(["xdotool", *args], env=env, capture_output=True, text=True).stdout

        win = xdo("search", "--onlyvisible", "--name", "^Convert File$").split()
        if not win:
            return False
        xdo("mousemove", "--window", win[0], "60", "115", "click", "1")
        time.sleep(0.3)
        xdo("key", "Return")
        return True


def convert(files: list[tuple[str, bytes]], display: int, name: str, cli: Path, stall: float = 25) -> dict[str, dict]:
    """Have WP open every file, count its pages and save it. `files`: (name with extension, content)."""
    found: dict[str, dict] = {}
    batch = Path(tempfile.mkdtemp(prefix="wp_import_"))
    try:
        for d in ("in", "out"):
            (batch / d).mkdir()
            (batch / d).chmod(0o777)
        batch.chmod(0o777)
        for i, (_, data) in enumerate(files, 1):
            (batch / "in" / f"{i}.wp").write_bytes(data)
        with Converting(display, batch) as wp:
            wp.name = name
            # Inside xwp the filter for Word 97 asks for a password that depends on the date and
            # refuses. Run by itself it works, but changes some letters ("demo"): the codes, the
            # notes and the length of the text are WP's, single letters are not.
            word = [i for i, (_, data) in enumerate(files, 1) if data[:4] == b"\xd0\xcf\x11\xe0"]
            if word:
                wp.docker("for f in " + " ".join(f"{i}.wp" for i in word) + "; do cp /batch/in/$f a.x; rm -f o; "
                          "timeout 60 setarch x86_64 -R /usr/lib/wp8/shbin10/fxwpf -ix0 -ox0 -iminww8 -omoutwp6 "
                          "-o o -t YFIQMUMLG a.x; [ -s o ] && cp o /batch/in/$f; done", detach=False)
            first = 1
            while first <= len(files):
                (batch / "m.src").write_text(C.MACRO % (first, len(files)))
                subprocess.run([str(cli), "encode-macro", "--src", str(batch / "m.src"), "--out", str(batch / "m.wcm")],
                               check=True, capture_output=True)
                wp.docker(f"cp /batch/m.wcm /work/m.wcm; exec setarch x86_64 -R /usr/lib/wp8/wpbin/xwp "
                          f"-display :{display} -macro /work/m.wcm", detach=True)
                last, asked = time.monotonic(), 0
                while first <= len(files):
                    label = files[first - 1][0]
                    hit = sorted((batch / "out").glob(f"{first}_*.wpd"))
                    if hit and hit[0].stat().st_size > 16:
                        time.sleep(0.3)
                        m = re.fullmatch(r"\d+_(\d+)_(-?\d+)\.wpd", hit[0].name)
                        found[label] = {"wpd": hit[0].read_bytes(), "pages": int(m[1])}
                        first, last, asked = first + 1, time.monotonic(), 0
                        continue
                    if not wp.alive() or time.monotonic() - last > stall:
                        wp.shot(WORK / "stall.png")
                        print(f"{label}: WP stopped, see {WORK / 'stall.png'}", file=sys.stderr)
                        first += 1
                        break
                    if asked < 3 and time.monotonic() - last > 1.5 and wp.choose_format():
                        asked += 1
                        time.sleep(1)
                    time.sleep(0.15)
                wp.stop()
    finally:
        shutil.rmtree(batch, ignore_errors=True)
    return found


def figures(cli: Path, wpd: Path) -> dict:
    """Words, and how often each of the codes that matter stands in a WP file."""
    info = json.loads(subprocess.run([str(cli), "inspect", "--wpd", str(wpd)], check=True, capture_output=True, text=True).stdout)
    codes = info["reveal_codes"]
    names = {"bold": "[Bold On]", "italic": "[Italic On]", "underline": "[Und On]", "notes": "note]", "tables": "[Tbl Def",
             "centred": "Center", "headers": "[Header", "footers": "[Footer", "columns": "[Col Def]"}
    return {"words": info["plain_text"].split(), **{k: codes.count(v) for k, v in names.items()}}


def pages_of(cli: Path, wpd: Path) -> int:
    with tempfile.TemporaryDirectory() as d:
        subprocess.run([str(cli), "export-pdf", "--wpd", str(wpd), "--out", f"{d}/o.pdf"], check=True, capture_output=True)
        out = subprocess.run(["pdfinfo", f"{d}/o.pdf"], check=True, capture_output=True, text=True).stdout
    return int(re.search(r"Pages:\s+(\d+)", out)[1])


def compare(cli: Path, source: Path, theirs: Path, pages: int) -> None:
    """Print what the import of wordexact and that of WP have of each."""
    ours = theirs.with_suffix(".ours.wpd")
    subprocess.run([str(cli), "convert", "--in", str(source), "--out", str(ours)], check=True, capture_output=True)
    a, b = figures(cli, ours), figures(cli, theirs)
    same = difflib.SequenceMatcher(None, [len(w) for w in a["words"]], [len(w) for w in b["words"]], autojunk=False).ratio()
    print(f"  words {len(a['words'])} (WP {len(b['words'])}, lengths alike {same:.3f}); pages {pages_of(cli, ours)} (WP {pages})")
    print("  " + "; ".join(f"{k} {a[k]} (WP {b[k]})" for k in a if k != "words"))


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("files", nargs="+", type=Path)
    ap.add_argument("--out", type=Path, required=True)
    ap.add_argument("--display", type=int, default=130)
    ap.add_argument("--name", default=f"wordexact_import_{os.getpid()}")
    ap.add_argument("--wp-cli", type=Path)
    ap.add_argument("--compare", action="store_true", help="import each file with wp-cli too and count both")
    a = ap.parse_args()
    import gate_phase10_live as G
    a.out.mkdir(parents=True, exist_ok=True)
    cli = (a.wp_cli or G.default_cli()).resolve()
    got = convert([(f.name, word97(f.read_bytes())) for f in a.files], a.display, a.name, cli)
    for f in a.files:
        r = got.get(f.name)
        if r:
            (a.out / f"{f.name}.wpd").write_bytes(r["wpd"])
        print(f"{f.name}: " + (f"{r['pages']} pages, {a.out / (f.name + '.wpd')}" if r else "WP did not open it"))
        if r and a.compare:
            compare(cli, f, a.out / f"{f.name}.wpd", r["pages"])
    return 0 if len(got) == len(a.files) else 1


if __name__ == "__main__":
    sys.exit(main())
