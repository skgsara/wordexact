#!/usr/bin/env python3
"""Draw wordexact's icon and write it as SVG, PNG and ICO into packaging/icons/.

The picture is our own: a sheet with lines of text, and below it the strip of codes that the
Reveal Codes pane shows. It is a list of polygons, so one description gives every format. Needs
only Python's standard library.
"""

from __future__ import annotations

import struct
import zlib
from pathlib import Path

OUT = Path(__file__).resolve().parent / "icons"
SIZES = (16, 24, 32, 48, 64, 128, 256)
ICO_SIZES = (16, 24, 32, 48, 64, 256)
SS = 8  # samples per pixel in each direction

INK, PAPER, FOLD = (38, 50, 56), (255, 255, 255), (207, 216, 220)
TEXT, STRIP, CHIP, MARK = (96, 125, 139), (0, 105, 92), (224, 242, 241), (239, 108, 0)


def rect(x0, y0, x1, y1):
    return [(x0, y0), (x1, y0), (x1, y1), (x0, y1)]


# In units of 1/256 of the icon, painted in this order.
SHAPES = [
    (INK, [(36, 8), (164, 8), (220, 64), (220, 248), (36, 248)]),
    (PAPER, [(46, 18), (154, 18), (210, 74), (210, 238), (46, 238)]),
    (INK, [(154, 18), (164, 8), (220, 64), (210, 74), (154, 74)]),
    (FOLD, [(162, 24), (204, 66), (162, 66)]),
    (TEXT, rect(64, 46, 136, 60)),
    (TEXT, rect(64, 78, 192, 90)),
    (TEXT, rect(64, 104, 192, 116)),
    (TEXT, rect(64, 130, 148, 142)),
    (MARK, rect(156, 124, 164, 148)),
    (STRIP, rect(8, 164, 248, 224)),
    # A code that starts something and the one that ends it, pointing at each other.
    (CHIP, [(24, 176), (82, 176), (104, 194), (82, 212), (24, 212)]),
    (CHIP, [(232, 176), (174, 176), (152, 194), (174, 212), (232, 212)]),
    (MARK, rect(120, 176, 136, 212)),
]


def raster(size):
    """RGBA rows with straight alpha."""
    n = size * SS
    samples = [None] * (n * n)
    for color, poly in SHAPES:
        scaled = [(x * n / 256, y * n / 256) for x, y in poly]
        ys = [p[1] for p in scaled]
        for j in range(max(0, int(min(ys))), min(n, int(max(ys)) + 1)):
            y = j + 0.5
            xs = sorted(x0 + (y - y0) * (x1 - x0) / (y1 - y0)
                        for (x0, y0), (x1, y1) in zip(scaled, scaled[1:] + scaled[:1]) if (y0 > y) != (y1 > y))
            for a, b in zip(xs[::2], xs[1::2]):
                for i in range(max(0, int(a + 0.5)), min(n, int(b + 0.5))):
                    samples[j * n + i] = color
    rows = []
    for py in range(size):
        row = bytearray()
        for px in range(size):
            r = g = b = a = 0
            for j in range(py * SS, (py + 1) * SS):
                for c in samples[j * n + px * SS:j * n + (px + 1) * SS]:
                    if c:
                        r, g, b, a = r + c[0], g + c[1], b + c[2], a + 1
            row += bytes((r // a, g // a, b // a, a * 255 // (SS * SS))) if a else b"\0\0\0\0"
        rows.append(bytes(row))
    return rows


def png(size):
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
    raw = b"".join(b"\0" + r for r in raster(size))
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b""))


def dib(size):
    """A 32-bit bitmap with an empty mask: what Windows expects for the small sizes."""
    rows = raster(size)
    pixels = b"".join(bytes(v for i in range(0, len(r), 4) for v in (r[i + 2], r[i + 1], r[i], r[i + 3]))
                      for r in reversed(rows))
    mask = bytes(((size + 31) // 32 * 4) * size)
    return struct.pack("<IiiHHIIiiII", 40, size, size * 2, 1, 32, 0, len(pixels) + len(mask), 0, 0, 0, 0) + pixels + mask


def ico():
    images = [(s, png(s) if s == 256 else dib(s)) for s in ICO_SIZES]
    head = struct.pack("<HHH", 0, 1, len(images))
    at, body = len(head) + 16 * len(images), b""
    for s, data in images:
        head += struct.pack("<BBBBHHII", s % 256, s % 256, 0, 0, 1, 32, len(data), at + len(body))
        body += data
    return head + body


def svg():
    lines = ['<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256">',
             "<!-- Written by packaging/make_icons.py. -->"]
    for (r, g, b), poly in SHAPES:
        points = " ".join(f"{x},{y}" for x, y in poly)
        lines.append(f'<polygon fill="#{r:02x}{g:02x}{b:02x}" points="{points}"/>')
    return ("\n".join(lines) + "\n</svg>\n").encode()


if __name__ == "__main__":
    OUT.mkdir(exist_ok=True)
    (OUT / "wordexact.svg").write_bytes(svg())
    (OUT / "wordexact.ico").write_bytes(ico())
    for size in SIZES:
        (OUT / f"wordexact-{size}.png").write_bytes(png(size))
    # For the window of the program, which needs no picture decoder this way.
    (OUT / "wordexact-48.rgba").write_bytes(b"".join(raster(48)))
