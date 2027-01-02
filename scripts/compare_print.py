#!/usr/bin/env python3
"""Page contents: WordPerfect 8.1's own PostScript against wordexact's export.

For every file of three sets (the fixtures of this repository, the 49 WP 6-8
files of the corpus, the 99 files Corel shipped) WP prints the file once
(`wp_print_reference.py`, headless). Its PostScript is kept in the gitignored
`reference/canvas_work/print/`, so only the first run is slow (`print`, about
20 minutes). `compare` exports the same file with `wp-cli export-ps` and compares
page by page:

  pages    the number of pages
  lines    a line is the text on one baseline, without spaces. It is equal when
           the same page has the same text
  base     lines with equal text whose baseline is the same (+- 2 WPU)
  words    first letters of WP's words in these lines
  at       those that stand in the same place from left to right (+- 2 WPU)
  face     letters in these lines with the same size and the same bold/italic
  rules    lines drawn: borders, table rules, underlines, strikeouts, graphics
           lines. Touching pieces are joined first. Equal: all four edges +- 4 WPU
  shapes   other drawings and pictures, counted only, not compared

Positions are in WPU (1/1200 inch) from the upper left corner of the page.
The codes of WP's symbol fonts do not name a character: such a letter counts as equal
to any one letter, or to none (wordexact draws some as shapes). `symbols` counts them.

WP prints with its driver "Passthru PostScript". Text in printer fonts then has the
widths of Times, Helvetica and Courier, and lines and pages end by these; the window
without a printer uses other widths. wordexact exports with the
printer's widths too (`--no-printer` exports with those of the window).

  python3 scripts/compare_print.py print   [--sets fixtures native shipped]
  python3 scripts/compare_print.py compare [--sets ...] [--out report.json] [--show NAME]

To see what a build as users get it does, run it with WORDEXACT_METRICS=/nonexistent
from a directory outside the repository (`--as-users` does both).
"""
from __future__ import annotations

import argparse
import collections
import hashlib
import json
import os
import pickle
import re
import statistics
import subprocess
import sys
import tempfile
import time
import unicodedata
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import compare_real_files as real  # noqa: E402
import wp_print_reference as wpr  # noqa: E402

REPO_ROOT = Path(__file__).resolve().parent.parent
CACHE = REPO_ROOT / "reference" / "canvas_work" / "print"
SETS = ("fixtures", "native", "shipped")
PARSER_VERSION = 15

# ------------------------------------------------------------ reading PostScript

TOKEN = re.compile(rb"\((?:\\.|[^\\()])*\)|%[^\n]*|<[0-9A-Fa-f\s]*>|[\[\]{}]|/?[^\s\[\]{}()<>/%]+|/", re.S)
NUMBER = re.compile(rb"-?\d+(?:\.\d*)?|-?\.\d+")


DOT = 4  # WPU, 1/300 inch


class Page:
    def __init__(self) -> None:
        self.height = 13200.0
        self.width = 10200.0
        self.glyphs: list[tuple] = []  # x, y (baseline from the top), char, size (WPU), bold, italic, symbol; WP's also: begins a word
        self.rects: list[tuple] = []  # x0, y0, x1, y1 from the top
        self.shapes: list[tuple] = []

    def as_dict(self) -> dict:
        return {"w": self.width, "h": self.height, "glyphs": self.glyphs, "rects": self.rects, "shapes": self.shapes}


def mul(a, b):
    """Matrix a applied first, then b."""
    return (a[0] * b[0] + a[1] * b[2], a[0] * b[1] + a[1] * b[3], a[2] * b[0] + a[3] * b[2],
            a[2] * b[1] + a[3] * b[3], a[4] * b[0] + a[5] * b[2] + b[4], a[4] * b[1] + a[5] * b[3] + b[5])


def bbox(points) -> tuple:
    xs, ys = [p[0] for p in points], [p[1] for p in points]
    return min(xs), min(ys), max(xs), max(ys)


def face_of(name: str) -> tuple[bool, bool, bool]:
    low = name.lower()
    return ("bold" in low or "black" in low or "heavy" in low, "italic" in low or "oblique" in low,
            bool(re.search(r"symbol|wp(roman|typographic|iconic|math|multinational|greek|phonetic|box|hebrew|cyrillic|"
                           r"japanese|arabic)|dingbat", low)))


# The printer's own faces, which WP only names in its PostScript (`/Times-RomanR 600 ff`). Their
# widths are those of the Adobe core fonts; the free URW faces that come with Ghostscript have the same.
URW = Path("/usr/share/fonts/type1/urw-base35")
URW_FILES = {"Times-Roman": "NimbusRoman-Regular", "Times-Bold": "NimbusRoman-Bold",
             "Times-Italic": "NimbusRoman-Italic", "Times-BoldItalic": "NimbusRoman-BoldItalic",
             "Helvetica": "NimbusSans-Regular", "Helvetica-Bold": "NimbusSans-Bold",
             "Helvetica-Oblique": "NimbusSans-Italic", "Helvetica-BoldOblique": "NimbusSans-BoldItalic",
             "Courier": "NimbusMonoPS-Regular", "Courier-Bold": "NimbusMonoPS-Bold",
             "Courier-Oblique": "NimbusMonoPS-Italic", "Courier-BoldOblique": "NimbusMonoPS-BoldItalic",
             "Symbol": "StandardSymbolsPS"}
NAMES = dict(zip(
    "\u20ac\u201a\u0192\u201e\u2026\u2020\u2021\u02c6\u2030\u2039\u0152\u2018\u2019\u201c\u201d\u2022\u2013\u2014\u02dc\u2122\u203a\u0153"
    "\xa1\xa2\xa3\xa4\xa5\xa6\xa7\xa8\xa9\xaa\xab\xac\xae\xaf\xb0\xb1\xb4\xb5\xb6\xb7\xb8\xba\xbb\xbc\xbd\xbe\xbf\xc6\xd0\xd7\xd8\xde\xdf\xe6\xf0\xf7\xf8\xfe",
    "Euro quotesinglbase florin quotedblbase ellipsis dagger daggerdbl circumflex perthousand guilsinglleft OE "
    "quoteleft quoteright quotedblleft quotedblright bullet endash emdash tilde trademark guilsinglright oe exclamdown "
    "cent sterling currency yen brokenbar section dieresis copyright ordfeminine guillemotleft logicalnot registered "
    "macron degree plusminus acute mu paragraph periodcentered cedilla ordmasculine guillemotright onequarter onehalf "
    "threequarters questiondown AE Eth multiply Oslash Thorn germandbls ae eth divide oslash thorn".split()))


def character(glyph: str) -> str | None:
    """The character of a glyph name such as `eacute` or `endash`."""
    if len(glyph) == 1:
        return glyph
    if not CHARACTERS:
        CHARACTERS.update({name: ch for ch, name in NAMES.items()})
        CHARACTERS.update(ASCII)
        CHARACTERS["quotesingle"] = "\u2019"  # how WP prints the typographic apostrophe
        for b in range(0xA0, 0x180):
            words = unicodedata.name(chr(b), "").split()
            if len(words) == 6 and words[0] == "LATIN":
                CHARACTERS[(words[3] if words[1] == "CAPITAL" else words[3].lower()) + words[5].lower()] = chr(b)
        for ch in "\xc4\xcb\xcf\xd6\xdc\xe4\xeb\xef\xf6\xfc\xff":
            CHARACTERS[unicodedata.normalize("NFD", ch)[0] + "dieresis"] = ch
        CHARACTERS["Aring"], CHARACTERS["aring"] = "\xc5", "\xe5"
    return CHARACTERS.get(glyph)


ASCII = dict(zip("space exclam quotedbl numbersign dollar percent ampersand quoteright parenleft parenright asterisk plus comma "
                 "hyphen period slash zero one two three four five six seven eight nine colon semicolon less equal greater "
                 "question at bracketleft backslash bracketright asciicircum underscore quoteleft braceleft bar braceright "
                 "asciitilde".split(), " !\"#$%&'()*+,-./0123456789:;<=>?@[\\]^_`{|}~"))
CHARACTERS: dict[str, str] = {}
# Quotes that WP takes from its symbol fonts.
OWN_QUOTE_SIGNS = {("WPRomanMultinationalRegular", 9): "\u2019", ("WPTypographicSymbolsRegular", 29): "\u2018"}
OWN_QUOTES = {b"\x81": "\u2019"}  # a code of wordexact's print for WP's glyph


def encoding(data: bytes) -> dict[int, str]:
    """Glyph names by code of the printer's own faces: `WPen` in WP's prolog, a list of names with
    numbers that say at which code the next name stands, over Adobe's standard encoding."""
    out = {c: n for c, (n, _) in adobe("Times-Roman")[0].items()}
    m = re.search(rb"/WPen StandardEncoding 256 array copy def 0\s*\[(.*?)\]", data, flags=re.S)
    at = 0
    for t in re.findall(rb"/?[A-Za-z0-9]+", m.group(1) if m else b""):
        if t[:1] == b"/":
            out[at] = t[1:].decode()
            at += 1
        else:
            at = int(t)
    return out


def adobe(name: str) -> tuple[dict, dict]:
    """(name, width) by code in the standard encoding, and width by name, of a core face."""
    if name not in CORE:
        f = URW / (URW_FILES.get(name, "NimbusRoman-Regular") + ".afm")
        if not f.is_file():
            sys.exit(f"{f} is missing: install Ghostscript's fonts (fonts-urw-base35)")
        by_code, by_name = {}, {}
        for m in re.finditer(r"^C (-?\d+) ; WX (\d+) ; N (\S+) ;", f.read_text("latin-1"), flags=re.M):
            by_name[m[3]] = float(m[2])
            if int(m[1]) >= 0:
                by_code[int(m[1])] = (m[3], float(m[2]))
        CORE[name] = (by_code, by_name)
    return CORE[name]


CORE: dict[str, tuple[dict, dict]] = {}


class WpPage:
    """Runs the page part of WP's PostScript: only the operators WP writes there."""

    IDENT = (1.0, 0.0, 0.0, 1.0, 0.0, 0.0)

    def __init__(self, fonts: dict, codes: dict[int, str]) -> None:
        self.page, self.fonts, self.encoding = Page(), fonts, codes
        self.ctm, self.saved = self.IDENT, []
        self.stack: list = []
        self.path: list[list[tuple]] = []
        self.curved = False
        self.cur = (0.0, 0.0)
        self.font, self.size, self.width = "", 200.0, 0.0
        self.core = False
        self.u = self.du = self.st = None
        self.drawn: list[tuple] = []
        self.level = 0
        self.word = True  # the next letter begins a word

    def at(self, x: float, y: float) -> tuple[float, float]:
        m = self.ctm
        return x * m[0] + y * m[2] + m[4], x * m[1] + y * m[3] + m[5]

    def pop(self, n: int) -> list:
        got = self.stack[-n:]
        del self.stack[-n:]
        return [v if isinstance(v, float) else 0.0 for v in got] if len(got) == n else [0.0] * n

    def rect(self, x0, y0, x1, y1) -> None:
        # A picture is drawn inside another coordinate system; its bars are part of it, no rules of the page.
        if self.level < 3:
            self.drawn.append((x0, y0, x1, y1))

    def turn(self, ctm: tuple) -> None:
        """Another matrix. The current point stays where it is on the paper."""
        m, n, (x, y) = self.ctm, ctm, self.cur
        px, py = x * m[0] + y * m[2] + m[4], x * m[1] + y * m[3] + m[5]
        det = n[0] * n[3] - n[1] * n[2]
        if det:
            px, py = px - n[4], py - n[5]
            self.cur = ((px * n[3] - py * n[2]) / det, (py * n[0] - px * n[1]) / det)
        self.ctm = ctm

    def show(self, raw: bytes, per: float = 0.0, wide: float = 0.0, code: int = -1) -> None:
        if self.core:
            by_name = adobe(self.font)[1]
            adv = {c: by_name.get(n, 0) * self.size / 1000 for c, n in self.encoding.items()}
        else:
            adv = self.fonts.get(self.font, {})
        bold, italic, symbol = face_of(self.font)
        x, y = self.cur
        for c in wpr.ps_string(raw):
            if c == 32 and (self.core or not symbol):  # in WP's symbol fonts 32 is a letter
                self.word = True
            else:
                px, py = self.at(x, y)
                ch = bytes([c]).decode("cp1252", "replace")
                unknown = symbol or c < 32  # a code of WP's own
                if (own := OWN_QUOTE_SIGNS.get((self.font.rstrip("0123456789"), c))) is not None:
                    ch, unknown = own, False
                if self.core:
                    ch = character(self.encoding.get(c, "")) or "?"
                    unknown = symbol or ch == "?" and c != 63
                self.page.glyphs.append((px, py, ch, self.size, bold, italic, unknown,
                                         self.word))
                self.word = False
            x += adv.get(c, 0) + per + (wide if c == code else 0)
        self.cur = (x, y)

    def paint(self, stroke: bool) -> None:
        for sub in self.path:
            if len(sub) < 2:
                continue
            pts = [self.at(*p) for p in sub]
            if pts[-1] == pts[0]:
                pts = pts[:-1]
            x0, y0, x1, y1 = bbox(pts)
            scale = abs(self.ctm[0]) or abs(self.ctm[1])
            axis = not self.curved and all(a[0] == b[0] or a[1] == b[1] for a, b in zip(pts, pts[1:] + pts[:1]))
            if stroke and axis and len(pts) == 2:
                h = self.width * scale / 2
                if y0 == y1:
                    self.rect(x0, y0 - h, x1, y1 + h)
                else:
                    self.rect(x0 - h, y0, x1 + h, y1)
            elif stroke and axis and len(pts) == 4:
                h = self.width * scale / 2
                self.rect(x0 - h, y0 - h, x1 + h, y0 + h)
                self.rect(x0 - h, y1 - h, x1 + h, y1 + h)
                self.rect(x0 - h, y0 - h, x0 + h, y1 + h)
                self.rect(x1 - h, y0 - h, x1 + h, y1 + h)
            elif not stroke and axis and len(pts) == 4:
                # WP leaves out the last dot of a filled bar on the right and below: a PostScript
                # printer also inks the dots that an edge only touches.
                self.rect(x0, y0 - DOT, x1 + DOT, y1)
            else:
                self.page.shapes.append((x0, y0, x1, y1))

    def under(self, start, offs, width) -> None:
        if start is None:
            return
        for off in offs:
            a, b = self.at(start[0], start[1] + off), self.at(self.cur[0], self.cur[1] + off)
            if b[0] > a[0]:
                self.rect(a[0], a[1] - width / 2, b[0], a[1] + width / 2)

    def run(self, data: bytes) -> dict:
        st = self.stack
        skip_hex = False
        data = re.sub(rb"%%BeginData.*?%%EndData", b"", data, flags=re.S)
        for m in TOKEN.finditer(data):
            t = m.group(0)
            c = t[0]
            if skip_hex:
                if re.fullmatch(rb"[0-9A-Fa-f]+", t) and t not in (b"c", b"f", b"bd", b"ed", b"b"):
                    continue
                skip_hex = False
            if c == 0x25:
                continue
            if NUMBER.fullmatch(t):
                st.append(float(t))
                continue
            if c == 0x28:
                st.append(t)
                continue
            if c in b"/[{<" or c in b"]}":
                if c == 0x2F:
                    st.append(t[1:].decode("latin-1"))
                continue
            op = t.decode("latin-1")
            if op == "m":
                self.cur, self.word = tuple(self.pop(2)), True
                self.path.append([self.cur])
            elif op == "S":
                if st:
                    self.show(st.pop())
            elif op in ("A", "W", "AW"):
                raw = st.pop()
                if op == "A":
                    ax, _ = self.pop(2)
                    self.show(raw, per=ax)
                elif op == "W":
                    cx, _, code = self.pop(3)
                    self.show(raw, wide=cx, code=int(code))
                else:
                    cx, _, code, ax, _ = self.pop(5)
                    self.show(raw, per=ax, wide=cx, code=int(code))
            elif op == "h":
                self.cur = (self.cur[0] + self.pop(1)[0], self.cur[1])
            elif op in ("rm", "rmoveto"):
                x, y = self.pop(2)
                self.cur = (self.cur[0] + x, self.cur[1] + y)
            elif op == "li":
                self.cur = tuple(self.pop(2))
                (self.path or [self.path.append([]) or []])[-1].append(self.cur)
            elif op == "cv":
                v = self.pop(6)
                if self.path:
                    self.path[-1] += [(v[0], v[1]), (v[2], v[3]), (v[4], v[5])]
                self.curved, self.cur = True, (v[4], v[5])
            elif op == "cp":
                pass
            elif op == "np":
                self.path, self.curved = [], False
            elif op in ("fill", "eofill", "f", "pf", "pff"):
                self.paint(False)
                if op in ("fill", "eofill", "f"):
                    self.path, self.curved = [], False
            elif op in ("s", "ps", "sp"):
                self.paint(True)
                if op == "s":
                    self.path, self.curved = [], False
            elif op == "w":
                self.width = self.pop(1)[0]
            elif op == "setfont/psz":
                pass
            elif op == "findfont":
                self.font, self.core = (st.pop() if st else ""), False
            elif op in ("ff", "ffs"):
                v = self.pop(1 if op == "ff" else 3)
                self.font, self.core, self.size = re.sub("R$", "", st.pop()), True, v[0] / 3
            elif op == "def":
                if len(st) >= 1 and isinstance(st[-1], float):
                    v = st.pop()
                    if st and st[-1] == "psz":
                        self.size = v
                    if st:
                        st.pop()
            elif op == "setfont":
                pass
            elif op == "mcm":
                st.append(self.ctm)
                self.level += 1
            elif op == "sm":
                while st and not isinstance(st[-1], tuple):
                    st.pop()
                if st:
                    self.turn(st.pop())
                    self.level = max(0, self.level - 1)
            elif op == "tr":
                x, y = self.pop(2)
                self.turn(mul((1, 0, 0, 1, x, y), self.ctm))
            elif op == "sc":
                x, y = self.pop(2)
                self.turn(mul((x, 0, 0, y, 0, 0), self.ctm))
            elif op == "re":
                a = self.pop(1)[0] % 360
                co, si = {0: (1, 0), 90: (0, 1), 180: (-1, 0), 270: (0, -1)}.get(a, (1, 0))
                self.turn(mul((co, si, -si, co, 0, 0), self.ctm))
            elif op in ("gs", "sv"):
                self.saved.append((self.ctm, self.cur, self.font, self.core, self.size, self.width,
                                   [list(p) for p in self.path], self.curved))
            elif op in ("gr", "rs", "restore"):
                if self.saved:
                    (self.ctm, self.cur, self.font, self.core, self.size, self.width, self.path,
                     self.curved) = self.saved.pop()
            elif op == "co":
                turn, length, across = self.pop(3)
                self.ctm = self.IDENT
                self.page.height, self.page.width = (across, length) if int(turn) % 2 else (length, across)
            elif op == "U":
                self.u = self.cur
            elif op == "u":
                self.under(self.u, (-24,), 12)
                self.u = None
            elif op == "DU":
                self.du = self.cur
            elif op == "du":
                self.under(self.du, (-24, -48), 12)
                self.du = None
            elif op == "ST":
                self.st = self.cur
            elif op == "st":
                self.under(self.st, (self.size / 4,), 10)
                self.st = None
            elif op in ("im", "is", "ic", "ieps"):
                skip_hex = op in ("im", "is")
                v = [x for x in st if isinstance(x, float)]
                if op == "im" and len(v) >= 6:
                    self.page.shapes.append(bbox([self.at(*v[-6:-4]), self.at(*v[-4:-2]), self.at(*v[-2:])]))
                else:
                    self.page.shapes.append((*self.at(0, 0), *self.at(0, 0)))
                while st and not isinstance(st[-1], tuple):
                    st.pop()
            elif op == "beginimage":
                # One row of a picture; what stands behind it up to `endimage` is its data.
                while st and not isinstance(st[-1], tuple):
                    st.pop()
                self.page.shapes.append((*self.at(0, 0), *self.at(0, 0)))
            elif op in ("g", "gd"):
                self.pop(1)
            if len(st) > 400:
                del st[:200]
        # Everything was kept with y upwards; turn it round now that the height is known.
        h = self.page.height
        self.page.glyphs = [(x, h - y, *r) for x, y, *r in self.page.glyphs]
        self.page.rects = [(a, h - d, c, h - b) for a, b, c, d in self.drawn]
        self.page.shapes = [(a, h - d, c, h - b) for a, b, c, d in self.page.shapes]
        return self.page.as_dict()


def read_wp(path: Path) -> list[dict]:
    """The pages of a PostScript file by WP; kept beside it, as reading takes long."""
    kept = path.with_suffix(f".v{PARSER_VERSION}.pickle")
    if kept.is_file() and kept.stat().st_mtime >= path.stat().st_mtime:
        return pickle.loads(kept.read_bytes())
    data = path.read_bytes()
    if not data:
        return []
    fonts: dict[str, dict[int, float]] = collections.defaultdict(dict)
    for m in re.finditer(rb"^/(\S+)\s+findfont begin\s*$(.*?)^end\s*$", data, flags=re.M | re.S):
        for w in re.finditer(rb"Widths (\d+) \[(-?[\d.]+) ", m.group(2)):
            fonts[m.group(1).decode("latin-1")][int(w.group(1))] = float(w.group(2))
    pages, codes = [], encoding(data)
    for chunk in re.split(rb"^%%Page: .*$", data[data.find(b"%%EndSetup"):], flags=re.M)[1:]:
        chunk = chunk.split(b"%%PageTrailer")[0]
        pages.append(WpPage(fonts, codes).run(chunk))
    kept.write_bytes(pickle.dumps(pages))
    return pages


OUR_TEXT = re.compile(rb"^\(((?:\\.|[^\\()])*)\) (-?[\d.]+) (-?[\d.]+) (T|TO)$")
OUR_LINE = re.compile(rb"^newpath (-?[\d.]+) (-?[\d.]+) moveto$")


def read_ours(path: Path) -> list[dict]:
    """The pages of a PostScript file by wordexact (one letter a line, `TF` for bars)."""
    k = 50 / 3
    pages = []
    data = path.read_bytes()
    first = re.search(rb"/PageSize \[([\d.]+) ([\d.]+)\]", data)
    for chunk in re.split(rb"^%%Page: .*$", data, flags=re.M)[1:]:
        p = Page()
        # The bounding box is in whole points; the paper that is set is exact.
        size = re.search(rb"/PageSize \[([\d.]+) ([\d.]+)\]", chunk) or first
        if size:
            p.width, p.height = float(size[1]) * k, float(size[2]) * k
        h, face, pt = p.height, (False, False, False), 0.0
        prev: list[bytes] = []
        seg: list[tuple] = []
        width, depth = 0.0, 0
        drawn = False  # inside the strokes of a letter
        turned: list = []  # the matrices of text that is turned, for every open gsave

        def at(x: float, y: float) -> tuple[float, float]:
            for m in reversed([m for m in turned if m]):
                x, y = m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]
            return x * k, h - y * k

        for ln in chunk.split(b"\n"):
            t = OUR_TEXT.match(ln)
            if t:
                raw = wpr.ps_string(b"(" + t[1] + b")")
                p.glyphs.append((*at(float(t[2]), float(t[3])), OWN_QUOTES.get(raw) or raw.decode("cp1252", "replace"), pt * k, *face))
                continue
            f = ln.split()
            if not f:
                continue
            if f[0] == b"gsave" and f[-1] == b"concat":
                turned.append([float(v.strip(b"[]")) for v in f[1:7]])
                depth += 1
                continue
            if f == [b"gsave"]:
                turned.append(None)
            elif f == [b"grestore"] and turned:
                turned.pop()
            if ln.startswith(b"% U+") and len(f) == 4:  # a letter drawn as strokes
                p.glyphs.append((*at(float(f[2]), float(f[3])), chr(int(f[1][2:], 16)), pt * k, *face[:2], True))
                drawn = True
                continue
            if drawn:
                drawn = f != [b"grestore"]
                continue
            op = f[-1]
            if op == b"SF":
                pt, face = float(f[0]), face_of(f[1].decode("latin-1"))
            elif op in (b"gsave", b"grestore"):
                depth = max(0, depth + (1 if op == b"gsave" else -1))
            elif op == b"TF":
                x, y, w, e = (float(v) * k for v in f[:4])
                (p.rects if depth < 2 else p.shapes).append((x, h - y - e, x + w, h - y))
            elif op == b"moveto" and f[0] == b"newpath":
                seg = [(float(f[1]) * k, h - float(f[2]) * k)]
            elif op == b"lineto":
                seg.append((float(f[0]) * k, h - float(f[1]) * k))
            elif op == b"setlinewidth":
                width = float(f[0]) * k
            elif op in (b"stroke", b"fill", b"eofill") and seg:
                x0, y0, x1, y1 = bbox(seg)
                if op == b"stroke" and (x0 == x1 or y0 == y1):
                    e = width / 2
                    (p.rects if depth < 2 else p.shapes).append(
                        (x0, y0 - e, x1, y1 + e) if y0 == y1 else (x0 - e, y0, x1 + e, y1))
                else:
                    p.shapes.append((x0, y0, x1, y1))
                seg = []
            elif op in (b"colorimage", b"image"):
                p.shapes.append((0, 0, 0, 0))
            prev = f
        # A letter with a shadow is set three times, its shadow a twentieth of the size away. WP's own
        # operator for it counts as one letter.
        kept: list[tuple] = []
        for g in p.glyphs:
            if g[2] in (" ", "\xa0"):  # a hard space; WP's are not read either
                continue
            if kept and g[2] == kept[-1][2]:
                dx, dy, off = g[0] - kept[-1][0], g[1] - kept[-1][1], g[3] / 20
                if abs(dx + off) < 1 and abs(dy + off) < 1:
                    kept[-1] = g
                    continue
                if abs(dx) < 0.1 and abs(dy) < 0.1:
                    continue
            kept.append(g)
        p.glyphs = kept
        pages.append(p.as_dict())
    return pages


# -------------------------------------------------------------------- comparing

SAME = str.maketrans({"\u2019": "'", "\u2018": "`", "\u00ad": "-", "\u201a": ","})


def lines_of(page: dict) -> list[dict]:
    """Letters grouped by baseline, each line from left to right. A watermark's large letters make a
    line of their own. A letter of a symbol font is an OTHER."""
    rows: dict[int, list] = collections.defaultdict(list)
    large = []
    usual = statistics.median([g[3] for g in page["glyphs"]] or [0])
    for g in page["glyphs"]:
        if g[3] > 3 * usual:
            large.append(g)
        else:
            rows[round(g[1])].append(g)
    out = [line_of(large)] if large else []
    keys = sorted(rows)
    while keys:
        y = keys.pop(0)
        row = rows[y]
        while keys and keys[0] - y <= 1:  # halves that were rounded apart
            row = row + rows[keys.pop(0)]
        out.append(line_of(row))
    return out


OTHER = "\ufffc"


def line_of(row: list[tuple]) -> dict:
    row.sort(key=lambda g: g[0])
    return {"y": row[0][1], "text": "".join(OTHER if g[6] else g[2] for g in row).translate(SAME), "g": row}


def same_text(wp: dict, us: dict) -> list[tuple] | None:
    """Pairs of the letters of two lines with the same text. A letter WP prints from a symbol font is
    any letter here, or none (wordexact draws some as shapes)."""
    if wp["text"] == us["text"]:
        return list(zip(wp["g"], us["g"]))
    if OTHER not in wp["text"] and OTHER not in us["text"]:
        return None
    a, b = wp["text"], us["text"]
    if len(a) == len(b):
        if all(x == y or OTHER in (x, y) for x, y in zip(a, b)):
            return list(zip(wp["g"], us["g"]))
        return None
    kept = [g for g, c in zip(wp["g"], a) if c != OTHER]
    return list(zip(kept, us["g"])) if kept and a.replace(OTHER, "") == b else None


def joined(rects: list[tuple]) -> list[tuple]:
    """Joins bars that touch end to end, so that it does not matter in which pieces they were drawn."""
    bars = {"h": [], "v": [], "b": []}
    for r in sorted(set(tuple(round(v) for v in r) for r in rects)):
        w, h = r[2] - r[0], r[3] - r[1]
        if w <= 0 or h <= 0:
            continue
        bars["h" if h <= 60 and w >= h else "v" if w <= 60 else "b"].append(r)
    out = []
    for kind, lo, hi, a, b in (("h", 0, 2, 1, 3), ("v", 1, 3, 0, 2)):
        groups = collections.defaultdict(list)
        for r in bars[kind]:
            groups[(r[a] // 2, (r[b] - r[a]) // 2)].append(r)
        for rs in groups.values():
            rs.sort(key=lambda r: r[lo])
            cur = list(rs[0])
            for r in rs[1:]:
                if r[lo] <= cur[hi] + 4:
                    cur[hi] = max(cur[hi], r[hi])
                else:
                    out.append(tuple(cur))
                    cur = list(r)
            out.append(tuple(cur))
    return out + bars["b"]


def compare_pages(wp: list[dict], us: list[dict]) -> tuple[collections.Counter, list[str]]:
    n: collections.Counter = collections.Counter(wp_pages=len(wp), pages=len(us))
    notes: list[str] = []
    for no, a in enumerate(wp, 1):
        la = lines_of(a)
        n["lines"] += len(la)
        n["symbols_wp"] += sum(g[6] for g in a["glyphs"])
        ra = joined(a["rects"])
        n["rules"] += len(ra)
        n["shapes_wp"] += len(a["shapes"])
        if no > len(us):
            continue
        b = us[no - 1]
        n["symbols"] += sum(g[6] for g in b["glyphs"])
        n["shapes"] += len(b["shapes"])
        lb = lines_of(b)
        rest = list(lb)
        lost = []
        for ln in la:
            n["letters"] += len(ln["text"])
            other = min((o for o in rest if o["text"] == ln["text"]), key=lambda o: abs(o["y"] - ln["y"]), default=None)
            pairs = same_text(ln, other) if other else None
            if pairs is None:
                for other in sorted(rest, key=lambda o: abs(o["y"] - ln["y"])):
                    pairs = same_text(ln, other)
                    if pairs is not None:
                        break
            if pairs is None:
                lost.append(ln)
                continue
            rest.remove(other)
            n["text"] += 1
            dy = other["y"] - ln["y"]
            n["base"] += abs(dy) <= 2
            if abs(dy) > 2:
                notes.append(f"p{no} y {ln['y']:.0f} baseline {dy:+.0f}: {ln['text'][:50]!r}")
            firsts = [(p, q) for k, (p, q) in enumerate(pairs) if k == 0 or p[7]]
            off = [q[0] - p[0] for p, q in firsts if abs(q[0] - p[0]) > 2]
            n["words"] += len(firsts)
            n["at"] += len(firsts) - len(off)
            if off:
                notes.append(f"p{no} y {ln['y']:.0f} {len(off)} of {len(firsts)} words off, first {off[0]:+.0f}, "
                             f"most {max(off, key=abs):+.0f}: {ln['text'][:50]!r}")
            for p, q in pairs:
                n["face_of"] += 1
                n["face"] += abs(p[3] - q[3]) <= 1.01 and p[4:6] == q[4:6]
        for ln in lost:
            near = min(rest, key=lambda o: abs(o["y"] - ln["y"]), default=None)
            notes.append(f"p{no} y {ln['y']:.0f} no such line: {ln['text'][:60]!r}"
                         + (f"; nearest {near['y']:.0f} {near['text'][:60]!r}" if near else ""))
        rb = joined(b["rects"])
        n["our_rules"] += len(rb)
        for r in ra:
            hit = next((q for q in rb if all(abs(u - v) <= 4 for u, v in zip(r, q))), None)
            if hit:
                rb.remove(hit)
                n["rules_at"] += 1
            else:
                notes.append(f"p{no} rule of WP not here: {r}")
        for q in rb:
            notes.append(f"p{no} rule only here: {q}")
    return n, notes


# ------------------------------------------------------------------------ files


def collect(sets: list[str]) -> list[dict]:
    out = []
    if "fixtures" in sets:
        for p in sorted((REPO_ROOT / "tests" / "fixtures").glob("*.wpd")):
            out.append({"set": "fixtures", "name": p.name, "path": p, "sha": hashlib.sha256(p.read_bytes()).hexdigest()})
    return out + [f for f in real.collect([s for s in sets if s != "fixtures"]) if f["set"] in sets]


def cached(f: dict) -> Path:
    return CACHE / (f["sha"][:16] + ".reflow2.ps")


def print_missing(files: list[dict], name: str, shard: tuple[int, int], batch: int = 10) -> None:
    """Prints what is not in the cache. WP keeps the line and page ends stored in a file where it sees
    no reason to lay the text out again, so they are taken out first."""
    CACHE.mkdir(parents=True, exist_ok=True)
    todo = list({f["sha"]: f for f in files if not cached(f).exists()}.values())
    todo.sort(key=lambda f: f["path"].stat().st_size)
    todo = todo[shard[0]::shard[1]]
    for k in range(0, len(todo), batch):
        group = todo[k:k + batch]
        with tempfile.TemporaryDirectory(dir=CACHE) as tmp:
            bare = {}
            for i, f in enumerate(group):
                bare[f["sha"]] = Path(tmp) / f"{i}.wpd"
                bare[f["sha"]].write_bytes(real.without_soft_ends(f["path"].read_bytes()))
            got = wpr.print_files(list(bare.values()), Path(tmp) / "ps", name=name)
            for f in group:
                ps = got[bare[f["sha"]]]
                if ps:
                    os.replace(ps, cached(f))
                else:
                    cached(f).write_bytes(b"")
        print(f"print: {min(k + batch, len(todo))} of {len(todo)}", flush=True)


def one(job: tuple) -> dict:
    f, cli, env, cwd, show, extra = job
    row = {"set": f["set"], "name": f["name"]}
    if not cached(f).exists():
        return row | {"error": "not printed yet"}
    wp = read_wp(cached(f))
    if not wp:
        return row | {"error": "WP printed nothing"}
    with tempfile.TemporaryDirectory() as tmp:
        out = Path(tmp) / "o.ps"
        r = subprocess.run([str(cli), "export-ps", "--wpd", str(f["path"]), "--out", str(out), *extra],
                           env=env, cwd=cwd, capture_output=True, text=True, timeout=600)
        if r.returncode:
            return row | {"error": r.stderr.strip()[-200:]}
        us = read_ours(out)
    n, notes = compare_pages(wp, us)
    return row | {"n": dict(n), "notes": notes if show else notes[:20000]}


COLUMNS = (("pages", "wp_pages"), ("text", "lines"), ("base", "text"), ("at", "words"), ("face", "face_of"),
           ("rules_at", "rules"))


def compare(files: list[dict], args) -> int:
    env, cwd = dict(os.environ), None
    if args.as_users:
        env["WORDEXACT_METRICS"] = "/nonexistent"
        cwd = tempfile.gettempdir()
    cli = args.wp_cli.resolve()
    extra = ["--window-fonts"] if args.no_printer else []
    jobs = [(f, cli, env, cwd, bool(args.show), extra) for f in files if not args.show or args.show in f["name"]]
    with ProcessPoolExecutor(args.jobs) as pool:
        rows = list(pool.map(one, jobs))
    total: dict[str, collections.Counter] = {}
    head = f"{'':34}" + "".join(f"{a:>15}" for a, _ in COLUMNS) + f"{'rules here':>12}"
    if args.per_file or args.show:
        print(head)
    for r in rows:
        if "error" in r:
            print(f"{r['name'][:33]:34} {r['error']}")
            continue
        n = collections.Counter(r["n"])
        t = total.setdefault(r["set"], collections.Counter())
        t.update(n)
        t["files"] += 1
        t["files_pages"] += n["pages"] == n["wp_pages"]
        t["files_all"] += all(n[a] == n[b] for a, b in COLUMNS) and n["our_rules"] == n["rules"]
        if args.per_file or args.show:
            print(f"{r['name'][:33]:34}" + "".join(f"{str(n[a]) + '/' + str(n[b]):>15}" for a, b in COLUMNS) + f"{n['our_rules']:>12}")
        if args.show:
            print("\n".join("   " + s for s in r["notes"]))
    print("\n" + head)
    for st, t in total.items():
        print(f"{st + f' ({t['files']})':34}" + "".join(f"{str(t[a]) + '/' + str(t[b]):>15}" for a, b in COLUMNS) + f"{t['our_rules']:>12}")
    for st, t in total.items():
        print(f"{st}: {t['files_pages']} of {t['files']} files with WP's page count, {t['files_all']} equal in everything compared; "
              f"baseline equal {100 * t['base'] / max(1, t['lines']):.1f}% of WP's lines; "
              f"symbols {t['symbols']} (WP {t['symbols_wp']}), shapes {t['shapes']} (WP {t['shapes_wp']})")
    if args.out:
        args.out.write_text(json.dumps({"summary": {k: dict(v) for k, v in total.items()}, "files": rows},
                                       indent=1, ensure_ascii=False) + "\n")
        print(f"report: {args.out}")
    return 0


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("step", choices=("print", "compare"))
    ap.add_argument("--sets", nargs="+", choices=SETS, default=list(SETS))
    ap.add_argument("--wp-cli", type=Path, default=REPO_ROOT / "target" / "release" / "wp-cli")
    ap.add_argument("--jobs", type=int, default=2)
    ap.add_argument("--out", type=Path)
    ap.add_argument("--per-file", action="store_true", help="one row for each file")
    ap.add_argument("--show", metavar="NAME", help="only files whose name contains NAME, with every difference")
    ap.add_argument("--as-users", action="store_true", help="without Corel's fonts and metrics, as users have it")
    ap.add_argument("--no-printer", action="store_true",
                    help="export with `--window-fonts`: printer fonts as WP's window has them "
                         "when no printer is chosen")
    ap.add_argument("--shard", default="1/1", help="K/N: with `print`, the K-th of N equal parts, to run N side by side")
    ap.add_argument("--container", default=f"wx3_canvas_print_{os.getpid()}", help="name of the print container")
    args = ap.parse_args()
    files = collect(args.sets)
    if args.step == "print":
        k, n = (int(x) for x in args.shard.split("/"))
        print_missing(files, args.container, (k - 1, n))
        return 0
    return compare(files, args)


if __name__ == "__main__":
    t0 = time.monotonic()
    code = main()
    print(f"{time.monotonic() - t0:.0f} s")
    sys.exit(code)
