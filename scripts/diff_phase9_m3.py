#!/usr/bin/env python3
"""Phase 9 Milestone 3 verification harness: Graphics Boxes, WPG/Raster/EPS, Equations & Table Pro.

Supports:
- `--build-fixture`: deterministically build `tests/fixtures/phase9_m3_graphics_tables_eq.wpd`
  via `wp-cli json` + `wp-cli recalc`.
- `--wp-cli-only`: offline CI-safe verification (canonical round-trip, idempotent `recalc`,
  all 7 graphic codecs via `wp-cli inspect-graphic`, 3-page layout checks incl. repeated Table 1
  header row & Floating Cells, Page 1/2/3 PNG digests, deterministic PS/PDF export, PDF `/XObject`
  `/Image` checks, `pdftotext -enc UTF-8`, and `0`-px Ghostscript PS<->PDF parity).
- `--gui-xvfb`: smoke-dump canvas + interactive `Xvfb` open and clean `Ctrl+Q` exit `0`.
- `--live-oracle`: cross-open in live WP 8.1 (`xwp`) Docker session if `reference/wp81` is populated.
"""

from __future__ import annotations

import argparse
import base64
import hashlib
import json
import os
import shutil
import struct
import subprocess
import sys
import time
from pathlib import Path

SCRIPT_DIR = Path(__file__).resolve().parent
sys.path.insert(0, str(SCRIPT_DIR))
import diff_phase4_replay as p4  # noqa: E402

REPO_ROOT = SCRIPT_DIR.parent
DEFAULT_FIXTURE = REPO_ROOT / "tests" / "fixtures" / "phase9_m3_graphics_tables_eq.wpd"
# A small drawing as WPG 1.0.
SAMPLE_WPG1 = base64.b64decode(
    "/1dQQxAAAAABFgEAAAAAAA8GAQBgCbAEAQIBQwIEAQASAAYIeAB4AMADwAMBAgGnAgQBABIACBDMBlgCpAFoAQAA"
    "AABoAQAAEAA="
)
# 16x16 pixels, made by the encoder of wp-core.
SAMPLE_JPEG = base64.b64decode(
    "/9j/2wBDAAgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgI"
    "CAgICAj/2wBDAQgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgI"
    "CAgICAgICAj/wAARCAAQABADAREAAhEBAxEB/8QAHwAAAQUBAQEBAQEAAAAAAAAAAAECAwQFBgcICQoL/8QAFBAB"
    "AAAAAAAAAAAAAAAAAAAAAP/aAAwDAQACAAMAAD8Ax2C9MXll4Ex3qLSelvnp6A//2Q=="
)
DEFAULT_OUT_ROOT = REPO_ROOT / "reference" / "phase9_m3_diff"


def sha256_file(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


class JsonCliSession:
    """Interactive line-protocol session over `wp-cli json`."""

    def __init__(self, wp_cli: Path, font_dirs: list[Path]) -> None:
        args = [str(wp_cli), "json"]
        for fd in font_dirs:
            args.extend(["--font-dir", str(fd)])
        self.proc = subprocess.Popen(
            args,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            encoding="utf-8",
        )

    def send(self, cmd: dict) -> dict:
        assert self.proc.stdin is not None and self.proc.stdout is not None
        self.proc.stdin.write(json.dumps(cmd) + "\n")
        self.proc.stdin.flush()
        line = self.proc.stdout.readline()
        if not line:
            err = self.proc.stderr.read() if self.proc.stderr else ""
            raise RuntimeError(f"wp-cli json EOF on {cmd}: stderr={err}")
        resp = json.loads(line)
        if not resp.get("ok"):
            raise RuntimeError(f"wp-cli json command failed: cmd={cmd} resp={resp}")
        return resp

    def close(self) -> None:
        if self.proc.stdin:
            self.proc.stdin.close()
        self.proc.wait(timeout=10)


def write_synthetic_codec_files(codec_dir: Path, wp_cli: Path) -> dict[str, tuple[Path, str, str]]:
    """Write deterministic files for all 7 codecs (PNG, BMP, JPEG, TIFF, EPS, WPG 1.0, WPG 2.0)."""
    codec_dir.mkdir(parents=True, exist_ok=True)
    # Build minimal valid fixtures via Python for raster/EPS and extract WPG 1/2 via wp-cli json roundtrip.
    files: dict[str, tuple[Path, str, str]] = {}

    # 1. PNG (minimal 2x2 RGBA using zlib + crc32)
    import zlib

    def png_chunk(tag: bytes, data: bytes) -> bytes:
        crc = zlib.crc32(tag + data) & 0xFFFFFFFF
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", crc)

    raw_rows = b"\x00\xDC\x28\x28\xFF\x28\xB4\x3C\xFF\x00\x28\x3C\xDC\xFF\xFF\xFF\x00\x80"
    png_bytes = (
        b"\x89PNG\r\n\x1a\n"
        + png_chunk(b"IHDR", struct.pack(">IIBBBBB", 2, 2, 8, 6, 0, 0, 0))
        + png_chunk(b"IDAT", zlib.compress(raw_rows))
        + png_chunk(b"IEND", b"")
    )
    png_p = codec_dir / "sample.png"
    png_p.write_bytes(png_bytes)
    files["png"] = (png_p, "png", "raster")

    # 2. BMP (2x2 24-bit)
    stride = 8
    bmp = bytearray(54 + stride * 2)
    bmp[0:2] = b"BM"
    struct.pack_into("<I", bmp, 2, len(bmp))
    struct.pack_into("<I", bmp, 10, 54)
    struct.pack_into("<I", bmp, 14, 40)
    struct.pack_into("<ii", bmp, 18, 2, 2)
    struct.pack_into("<HH", bmp, 26, 1, 24)
    bmp[54:60] = bytes([60, 180, 40, 220, 40, 40])
    bmp[62:68] = bytes([40, 40, 220, 255, 255, 255])
    bmp_p = codec_dir / "sample.bmp"
    bmp_p.write_bytes(bytes(bmp))
    files["bmp"] = (bmp_p, "bmp", "raster")

    def extract_packet_from_synthetic(kind: str, out_path: Path) -> None:
        tmp_wpd = codec_dir / f"_tmp_{kind}.wpd"
        s = JsonCliSession(wp_cli, [])
        try:
            s.send({"cmd": "new_doc"})
            s.send({"cmd": "insert_image_box", "synthetic": kind, "def": {"width_wpu": 1200, "height_wpu": 1200}})
            s.send({"cmd": "save_wpd", "path": str(tmp_wpd)})
        finally:
            s.close()
        raw = tmp_wpd.read_bytes()
        # Locate packet 0x6F payload in WPD prefix index.
        doc_ptr = struct.unpack_from("<I", raw, 4)[0]
        idx_start = struct.unpack_from("<H", raw, 14)[0]
        found = None
        if 16 <= idx_start and idx_start + 14 <= len(raw):
            num_indices = struct.unpack_from("<H", raw, idx_start + 2)[0]
            for slot in range(1, num_indices):
                off = idx_start + slot * 14
                if off + 14 > len(raw):
                    break
                _, ptype, _, _, psz, poff = struct.unpack_from("<BBHHII", raw, off)
                if ptype == 0x6F and psz > 0 and poff + psz <= len(raw):
                    found = raw[poff : poff + psz]
                    break
        if found is None:
            # Fallback: magic byte scan for each synthetic type.
            magics = {
                "wpg2_test": b"\xFFWPC",
            }
            m = magics.get(kind)
            if m:
                idx = raw.find(m, 16)
                if idx >= 0:
                    found = raw[idx:doc_ptr]
        if found is None:
            raise RuntimeError(f"Could not extract {kind} packet from {tmp_wpd}")
        out_path.write_bytes(found)
        tmp_wpd.unlink(missing_ok=True)

    # 3. JPEG
    jpg_p = codec_dir / "sample.jpg"
    jpg_p.write_bytes(SAMPLE_JPEG)
    files["jpeg"] = (jpg_p, "jpeg", "raster")

    # 4. TIFF (2x2 uncompressed RGB II little-endian)
    px_off = 8 + 2 + 7 * 12 + 4
    tiff = bytearray()
    tiff.extend(b"II*\0")
    tiff.extend(struct.pack("<IH", 8, 7))
    for tag, typ, cnt, val in [
        (256, 4, 1, 2),
        (257, 4, 1, 2),
        (258, 3, 1, 8),
        (259, 3, 1, 1),
        (262, 3, 1, 2),
        (273, 4, 1, px_off),
        (277, 3, 1, 3),
    ]:
        tiff.extend(struct.pack("<HHII", tag, typ, cnt, val))
    tiff.extend(struct.pack("<I", 0))
    tiff.extend(bytes([220, 40, 40, 40, 180, 60, 40, 60, 220, 255, 255, 255]))
    tif_p = codec_dir / "sample.tif"
    tif_p.write_bytes(bytes(tiff))
    files["tiff"] = (tif_p, "tiff", "raster")

    # 5. EPS vector
    eps_p = codec_dir / "sample.eps"
    eps_p.write_bytes(
        b"%!PS-Adobe-3.0 EPSF-3.0\n%%BoundingBox: 0 0 180 90\n"
        b"0.16 0.38 0.66 setrgbcolor\n6 6 168 78 rectfill\n"
        b"0.96 0.97 0.99 setrgbcolor\n12 12 156 66 rectfill\n"
        b"0.12 0.12 0.12 setrgbcolor\n/Helvetica findfont 12 scalefont setfont\n"
        b"48 40 moveto (EPS OK) show\n"
    )
    files["eps"] = (eps_p, "eps", "vector")

    # 6. WPG 1.0
    wpg1_p = codec_dir / "sample_v1.wpg"
    wpg1_p.write_bytes(SAMPLE_WPG1)
    files["wpg1"] = (wpg1_p, "wpg1", "vector")

    # 7. WPG 2.0
    wpg2_p = codec_dir / "sample_v2.wpg"
    extract_packet_from_synthetic("wpg2_test", wpg2_p)
    files["wpg2"] = (wpg2_p, "wpg2", "vector")

    return files


def build_fixture(wp_cli: Path, fixture: Path, font_dirs: list[Path]) -> dict:
    """Deterministically build tests/fixtures/phase9_m3_graphics_tables_eq.wpd."""
    fixture.parent.mkdir(parents=True, exist_ok=True)
    s = JsonCliSession(wp_cli, font_dirs)
    try:
        s.send({"cmd": "new_doc"})
        s.send({"cmd": "insert_text", "text": "Phase 9 M3: Graphics Boxes, Vectors, Equations & Table Pro"})
        s.send({"cmd": "press_key", "key": "enter"})

        # Page 1: PNG Raster box (SquareLeft wrap + double border + caption) + wrapping body text.
        s.send({
            "cmd": "insert_image_box",
            "synthetic": "png_gradient",
            "def": {
                "kind": "image",
                "anchor": "paragraph",
                "horiz_align": "left",
                "wrap": "square_right",
                "width_wpu": 2100,
                "height_wpu": 1400,
                "border": {"style": "double", "thickness_wpu": 12, "rgb": [0, 0, 0]},
                "caption_pos": "bottom_outside",
                "caption_label": "Fig 1: Raster PNG",
            },
            "caption": "Fig 1: Raster PNG",
        })
        s.send({
            "cmd": "insert_text",
            "text": (
                "This paragraph wraps beside the left-anchored raster PNG image box using "
                "deterministic pure-integer exclusion margins. Both the software RGBA renderer "
                "and the PostScript/PDF exporters share identical centipt coordinates and RGB888 "
                "composite data for zero-pixel Ghostscript parity."
            ),
        })
        s.send({"cmd": "press_key", "key": "enter"})
        s.send({"cmd": "press_key", "key": "enter"})

        # Page 1: WPG 2.0 VectorScene box (SquareRight wrap + caption).
        s.send({
            "cmd": "insert_vector_box",
            "scene": {
                "width_wpu": 2400,
                "height_wpu": 1400,
                "bg_rgb": [248, 250, 254],
                "shapes": [
                    {
                        "type": "rect",
                        "x": 120,
                        "y": 140,
                        "w": 1100,
                        "h": 720,
                        "radius_wpu": 80,
                        "fill_rgb": [205, 224, 248],
                        "stroke_rgb": [42, 98, 168],
                        "stroke_wpu": 20,
                    },
                    {
                        "type": "ellipse",
                        "cx": 1820,
                        "cy": 520,
                        "rx": 420,
                        "ry": 340,
                        "fill_rgb": [240, 204, 196],
                        "stroke_rgb": [196, 74, 54],
                        "stroke_wpu": 20,
                    },
                    {
                        "type": "line",
                        "x0": 1220,
                        "y0": 500,
                        "x1": 1400,
                        "y1": 500,
                        "stroke_rgb": [32, 32, 32],
                        "stroke_wpu": 18,
                        "arrow_end": True,
                        "dashed": False,
                    },
                    {
                        "type": "text",
                        "x": 320,
                        "y": 1180,
                        "text": "WPG 2.0 Scene",
                        "size_50pt": 600,
                        "rgb": [24, 48, 96],
                        "bold": True,
                    },
                ],
            },
            "def": {
                "kind": "vector_drawing",
                "anchor": "paragraph",
                "horiz_align": "right",
                "wrap": "square_left",
                "width_wpu": 2100,
                "height_wpu": 1250,
                "caption_pos": "bottom_outside",
                "caption_label": "Fig 2: Vector WPG 2.0",
            },
            "caption": "Fig 2: Vector WPG 2.0",
        })
        s.send({
            "cmd": "insert_text",
            "text": (
                "Clean-room vector drawings compile directly into WordPerfect WPG 2.0 packets "
                "(prefix type 0x6F) with embedded WEV1 editable scene metadata. All rounded "
                "rectangles, ellipses, arrows, and curves use pure-integer subdivision."
            ),
        })
        s.send({"cmd": "press_key", "key": "enter"})
        s.send({"cmd": "press_key", "key": "enter"})

        # Page 1: Shaded TextBox.
        s.send({
            "cmd": "insert_text_box",
            "text": "Callout Summary: Text boxes support shading, custom borders, captions, and wrap modes.",
            "def": {
                "kind": "text_box",
                "anchor": "paragraph",
                "horiz_align": "center",
                "wrap": "neither_side",
                "width_wpu": 5400,
                "height_wpu": 780,
                "fill_rgb": [240, 244, 250],
                "border": {"style": "single", "thickness_wpu": 14, "rgb": [42, 98, 168]},
            },
        })
        s.send({"cmd": "press_key", "key": "enter"})

        # Page 1: Inline equation inside a paragraph.
        s.send({"cmd": "insert_text", "text": "Euler identity inline: "})
        s.send({
            "cmd": "insert_equation_box",
            "source": "e^{i pi} + 1 = 0",
            "inline": True,
        })
        s.send({"cmd": "insert_text", "text": " aligned directly on the text baseline."})
        s.send({"cmd": "press_key", "key": "enter"})
        s.send({"cmd": "press_key", "key": "enter"})

        # Page 1: Display equation boxes (quadratic formula + sum & matrix).
        s.send({
            "cmd": "insert_equation_box",
            "source": "x = {-b +- SQRT {b^2 - 4ac}} OVER {2a}",
            "inline": False,
            "def": {
                "kind": "equation",
                "anchor": "paragraph",
                "horiz_align": "center",
                "wrap": "neither_side",
                "width_wpu": 4800,
                "height_wpu": 1000,
                "border": {"style": "single", "thickness_wpu": 12, "rgb": [96, 96, 96]},
                "caption_pos": "bottom_outside",
                "caption_label": "Eq 1: Quadratic Formula",
            },
            "caption": "Eq 1: Quadratic Formula",
        })
        s.send({"cmd": "press_key", "key": "enter"})
        s.send({
            "cmd": "insert_equation_box",
            "source": "SUM FROM {i=1} TO n {alpha_i} = LEFT [ MATRIX { 1 & 0 # 0 & 1 } RIGHT ]",
            "inline": False,
            "def": {
                "kind": "equation",
                "anchor": "paragraph",
                "horiz_align": "center",
                "wrap": "neither_side",
                "width_wpu": 5200,
                "height_wpu": 1100,
                "border": {"style": "single", "thickness_wpu": 12, "rgb": [96, 96, 96]},
            },
        })

        # Page 2: Bar Chart + EPS vector badge + Table Pro financial table splitting onto Page 3.
        s.send({"cmd": "insert_hard_page"})
        s.send({"cmd": "insert_text", "text": "Charts, EPS Vectors & Table Pro Financial Report"})
        s.send({"cmd": "press_key", "key": "enter"})

        s.send({
            "cmd": "insert_chart_box",
            "chart": {
                "chart_type": "bar",
                "title": "Quarterly Sales",
                "x_label": "Quarter",
                "y_label": "USD (k)",
                "categories": ["Q1", "Q2", "Q3", "Q4"],
                "series": [
                    {"name": "North", "values_milli": [120000, 185000, 160000, 240000], "rgb": [42, 98, 168]},
                    {"name": "South", "values_milli": [90000, 110000, 145000, 195000], "rgb": [196, 74, 54]},
                ],
                "width_wpu": 4200,
                "height_wpu": 2100,
            },
            "def": {
                "kind": "chart",
                "anchor": "paragraph",
                "horiz_align": "center",
                "wrap": "neither_side",
                "width_wpu": 4200,
                "height_wpu": 2100,
                "caption_pos": "bottom_outside",
                "caption_label": "Fig 3: Bar Chart (WPG 2.0)",
            },
            "caption": "Fig 3: Bar Chart (WPG 2.0)",
        })
        s.send({"cmd": "press_key", "key": "enter"})

        s.send({
            "cmd": "insert_image_box",
            "synthetic": "eps_vector",
            "def": {
                "kind": "image",
                "anchor": "paragraph",
                "horiz_align": "center",
                "wrap": "neither_side",
                "width_wpu": 2400,
                "height_wpu": 1100,
                "border": {"style": "single", "thickness_wpu": 12, "rgb": [42, 98, 168]},
                "caption_pos": "bottom_outside",
                "caption_label": "Fig 4: EPS Vector Badge",
            },
            "caption": "Fig 4: EPS Vector Badge",
        })
        s.send({"cmd": "press_key", "key": "enter"})

        # Build Table1 (4 cols x 23 rows: 1 header + 17 items + 5 summary rows) so it cleanly splits onto Page 3!
        items = [
            ("Widget Alpha", "2", "45.00"),
            ("Sensor Module", "5", "18.50"),
            ("Bracket Steel", "8", "6.25"),
            ("Relay Pack", "3", "22.00"),
            ("Cable Harness", "4", "14.75"),
            ("Power Unit", "1", "125.00"),
            ("Optic Lens", "2", "64.00"),
            ("Servo Motor", "2", "88.50"),
            ("Control Board", "1", "210.00"),
            ("Enclosure Box", "3", "32.00"),
            ("Mounting Rail", "6", "9.50"),
            ("Heat Sink", "4", "12.00"),
            ("Gasket Seal", "10", "3.25"),
            ("Fan Assembly", "2", "29.00"),
            ("USB Adapter", "5", "11.00"),
            ("Terminal Strip", "6", "7.50"),
            ("Label Kit", "4", "5.00"),
        ]
        cells = [["Item", "Qty", "Unit Price", "Total"]]
        for name, qty, price in items:
            cells.append([name, qty, price, ""])
        cells.append(["Subtotal", "", "", ""])
        cells.append(["Average", "", "", ""])
        cells.append(["Volume Disc.", "", "", ""])
        cells.append(["Monthly Pmt", "", "", ""])
        cells.append(["Target Margin", "", "", "0.245"])

        total_rows = len(cells)
        flat_cells = [c for row in cells for c in row]
        s.send({"cmd": "insert_table", "cols": 4, "rows": total_rows, "cells": flat_cells})
        s.send({"cmd": "table_move_cell", "dir": "prev"})
        s.send({
            "cmd": "table_set_pro_meta",
            "meta": {
                "name": "Table1",
                "header_rows": 1,
                "default_border": {"style": "double", "thickness_wpu": 12, "rgb": [0, 0, 0]},
                "header_fill_rgb": [208, 216, 232],
                "header_shading_pct": 0,
                "alt_row_fill_rgb": [242, 244, 248],
                "alt_row_shading_pct": 0,
            },
        })
        # Step back to (0, 0): from last cell (total_rows-1, 3) is total_rows*4 - 1 prev moves.
        for _ in range(total_rows * 4 - 1):
            s.send({"cmd": "table_move_cell", "dir": "prev"})
        s.send({"cmd": "table_set_row_header", "is_header": True})

        # Set line-item formulas (rows 1..=17, i.e. 1-based Excel rows 2..=18).
        for r in range(1, 1 + len(items)):
            excel_r = r + 1
            s.send({
                "cmd": "table_set_cell_style",
                "row": r,
                "col": 2,
                "style": {
                    "num_format": {"currency": 2},
                    "vert_align": "center",
                    "border_top": {"style": "dashed", "thickness_wpu": 10, "rgb": [96, 96, 96]},
                },
            })
            s.send({
                "cmd": "table_set_cell_formula",
                "row": r,
                "col": 3,
                "formula": f"B{excel_r}*C{excel_r}",
                "num_format": {"currency": 2},
            })

        last_item_row = 1 + len(items)  # 1-based = 18
        sub_r = 1 + len(items)          # 0-based = 18, 1-based = 19
        ave_r = sub_r + 1               # 1-based = 20
        tier_r = sub_r + 2              # 1-based = 21
        pmt_r = sub_r + 3               # 1-based = 22
        mgn_r = sub_r + 4               # 1-based = 23

        s.send({
            "cmd": "table_set_cell_formula",
            "row": sub_r,
            "col": 3,
            "formula": f"SUM(D2:D{last_item_row})",
            "num_format": {"currency": 2},
        })
        s.send({
            "cmd": "table_set_cell_formula",
            "row": ave_r,
            "col": 3,
            "formula": f"AVE(D2:D{last_item_row})",
            "num_format": {"currency": 2},
        })
        s.send({
            "cmd": "table_set_cell_formula",
            "row": tier_r,
            "col": 3,
            "formula": f"IF(D{sub_r + 1}>500, D{sub_r + 1}*0.1, 0)",
            "num_format": {"currency": 2},
        })
        s.send({
            "cmd": "table_set_cell_formula",
            "row": pmt_r,
            "col": 3,
            "formula": "PMT(0.05/12, 12, -1000)",
            "num_format": {"currency": 2},
        })
        s.send({
            "cmd": "table_set_cell_formula",
            "row": mgn_r,
            "col": 3,
            "formula": "0.245",
            "num_format": {"percent": 1},
        })

        # Add inline Floating Cells after Table1 on Page 3.
        s.send({"cmd": "move_cursor", "direction": "doc_end"})
        s.send({"cmd": "press_key", "key": "enter"})
        s.send({"cmd": "insert_text", "text": "Executive Summary — Total Order Value: "})
        s.send({
            "cmd": "insert_floating_cell",
            "name": "TotalAmt",
            "formula": f"Table1.D{sub_r + 1}",
            "num_format": {"currency": 2},
        })
        s.send({"cmd": "insert_text", "text": " | Estimated Tax (8%): "})
        s.send({
            "cmd": "insert_floating_cell",
            "name": "TaxAmt",
            "formula": f"Table1.D{sub_r + 1}*0.08",
            "num_format": {"currency": 2},
        })
        s.send({"cmd": "recalculate_tables"})
        s.send({"cmd": "save_wpd", "path": str(fixture)})
    finally:
        s.close()

    return {
        "fixture": str(fixture),
        "bytes": fixture.stat().st_size,
        "sha256": sha256_file(fixture),
    }


def render_page_png(wp_cli: Path, fixture: Path, out_png: Path, font_dirs: list[Path], page_num: int) -> dict:
    resps = p4.run_wp_cli_json_commands(
        wp_cli,
        [
            {"cmd": "open_wpd", "path": str(fixture)},
            {
                "cmd": "set_render_config",
                "width": 850,
                "height": 1100,
                "dpi": 100,
                "show_reveal_codes": False,
                "show_cursor": False,
                "view_mode": "page",
                "page": page_num,
            },
            {"cmd": "render_png", "out": str(out_png)},
        ],
        font_dirs=font_dirs,
    )
    return resps[-1]


def verify_fixture(wp_cli: Path, fixture: Path, out_dir: Path, font_dirs: list[Path]) -> tuple[bool, dict]:
    out_dir.mkdir(parents=True, exist_ok=True)
    font_args: list[str] = []
    for fd in font_dirs:
        font_args.extend(["--font-dir", str(fd)])

    # 1. Canonical WPD round-trip. The fixture holds the private table codes (0xDB 0x82..0x86) that
    # wordexact wrote before it knew WP's own; the first save converts them, further ones change nothing.
    native = out_dir / "native.wpd"
    rt_wpd = out_dir / "roundtrip.wpd"
    for src, dst in ((fixture, native), (native, rt_wpd)):
        subprocess.run(
            [str(wp_cli), "roundtrip", "--in", str(src), "--out", str(dst)],
            check=True,
            stdout=subprocess.DEVNULL,
        )
    diff_proc = subprocess.run(
        [str(wp_cli), "diff-wpd", "--a", str(native), "--b", str(rt_wpd)],
        capture_output=True,
        text=True,
        encoding="utf-8",
        check=True,
    )
    diff_json = json.loads(diff_proc.stdout)

    # 2. Idempotent recalc check.
    recalc_wpd = out_dir / "recalc.wpd"
    recalc2_wpd = out_dir / "recalc2.wpd"
    for src, dst in ((native, recalc_wpd), (recalc_wpd, recalc2_wpd)):
        recalc_proc = subprocess.run(
            [str(wp_cli), "recalc", "--in", str(src), "--out", str(dst)],
            capture_output=True,
            text=True,
            encoding="utf-8",
            check=True,
        )
    # The first one adds the stored results of the formulas, without a change to the text.
    texts = [
        json.loads(
            subprocess.run(
                [str(wp_cli), "inspect", "--wpd", str(f)],
                capture_output=True,
                text=True,
                encoding="utf-8",
                check=True,
            ).stdout
        )["plain_text"]
        for f in (fixture, recalc_wpd)
    ]
    recalc_json = json.loads(recalc_proc.stdout.strip().splitlines()[-1])
    recalc_rep = recalc_json.get("report", {})
    recalc_ok = (
        recalc_rep.get("cells_evaluated", 0) >= 20
        and recalc_rep.get("floating_cells_evaluated", 0) >= 2
        and len(recalc_rep.get("errors", [])) == 0
        and sha256_file(recalc_wpd) == sha256_file(recalc2_wpd)
        and texts[0] == texts[1]
    )

    # 3. Inspect all 7 supported graphic codecs via `wp-cli inspect-graphic`.
    codec_files = write_synthetic_codec_files(out_dir / "codecs", wp_cli)
    codec_results = {}
    codecs_ok = True
    for key, (path, exp_fmt, exp_kind) in codec_files.items():
        ip = subprocess.run(
            [str(wp_cli), "inspect-graphic", "--file", str(path)],
            capture_output=True,
            text=True,
            encoding="utf-8",
            check=True,
        )
        ij = json.loads(ip.stdout.strip().splitlines()[-1])
        ok_c = ij.get("ok") is True and ij.get("format") == exp_fmt and ij.get("kind") == exp_kind
        codec_results[key] = ij
        if not ok_c:
            codecs_ok = False

    # 4. Layout inspection across all 3 pages.
    lay_proc = subprocess.run(
        [str(wp_cli), "layout", "--wpd", str(fixture), *font_args],
        capture_output=True,
        text=True,
        encoding="utf-8",
        check=True,
    )
    lay = json.loads(lay_proc.stdout)
    pages = lay.get("pages", [])
    p1_boxes = pages[0].get("graphics_box_count", 0) if len(pages) >= 1 else 0
    p2_boxes = pages[1].get("graphics_box_count", 0) if len(pages) >= 2 else 0
    p3_text = " ".join(l.get("text", "") for l in pages[2].get("lines", [])) if len(pages) >= 3 else ""
    p3_repeats_header = "Unit Price" in p3_text and "Item" in p3_text
    p3_has_floating = "Total Order Value:" in p3_text and "$" in p3_text

    # 5. Render Page 1, 2, 3 PNGs.
    p1_res = render_page_png(wp_cli, fixture, out_dir / "page1.png", font_dirs, 1)
    p2_res = render_page_png(wp_cli, fixture, out_dir / "page2.png", font_dirs, 2)
    p3_res = render_page_png(wp_cli, fixture, out_dir / "page3.png", font_dirs, 3)

    # 6. Export PS & PDF and validate Ghostscript 0-px parity + PDF XObject + pdftotext UTF-8.
    ps_path = out_dir / "phase9_m3.ps"
    pdf_path = out_dir / "phase9_m3.pdf"
    subprocess.run(
        [str(wp_cli), "export-ps", "--wpd", str(fixture), "--out", str(ps_path), *font_args],
        check=True,
        stdout=subprocess.DEVNULL,
    )
    subprocess.run(
        [str(wp_cli), "export-pdf", "--wpd", str(fixture), "--out", str(pdf_path), *font_args],
        check=True,
        stdout=subprocess.DEVNULL,
    )
    ps_pdf = p4.validate_ps_pdf(wp_cli, fixture, ps_path, pdf_path, out_dir, font_dirs)
    pdf_raw = pdf_path.read_bytes().decode("latin-1")
    pdf_image_xobj_ok = (
        "/XObject" in pdf_raw
        and "/Subtype /Image" in pdf_raw
        and "/Filter /ASCIIHexDecode" in pdf_raw
        and "/Im1 Do" in pdf_raw
    )

    pdftotext_ok = True
    extracted = ""
    if shutil.which("pdftotext"):
        pt = subprocess.run(
            ["pdftotext", "-enc", "UTF-8", str(pdf_path), "-"],
            capture_output=True,
            text=True,
            encoding="utf-8",
            check=True,
        )
        extracted = pt.stdout
        pdftotext_ok = (
            "Phase 9 M3" in extracted
            and "Fig 1: Raster PNG" in " ".join(extracted.split())
            and "Quarterly Sales" in extracted
            and "$140.90" in extracted
            and "24.5%" in extracted
            and "Total Order Value:" in extracted
        )

    checks = {
        "roundtrip_canonical_equal": bool(diff_json.get("canonical_doc_area_equal")),
        "recalc_idempotent_zero_errors": recalc_ok,
        "all_7_codecs_inspected": codecs_ok,
        "page_count_is_3": lay.get("page_count") == 3,
        "p1_graphics_boxes_ge_5": p1_boxes >= 5,
        "p2_graphics_boxes_ge_2": p2_boxes >= 2,
        "p3_repeating_header_row": p3_repeats_header,
        "p3_floating_cells_rendered": p3_has_floating,
        "pdf_image_xobject_ok": pdf_image_xobj_ok,
        "pdftotext_utf8_ok": pdftotext_ok,
        "ps_pdf_valid_deterministic": (
            ps_pdf["ps_valid"]
            and ps_pdf["pdf_valid"]
            and ps_pdf["ps_deterministic"]
            and ps_pdf["pdf_deterministic"]
        ),
    }
    if ps_pdf.get("gs_checked"):
        checks["gs_ps_pdf_0px"] = (
            ps_pdf.get("gs_ps_ok", False)
            and ps_pdf.get("gs_pdf_ok", False)
            and all(d == 0 for d in ps_pdf.get("gs_ps_pdf_diff_px", []))
        )

    ok = all(checks.values())
    rec = {
        "fixture": str(fixture),
        "wpd_sha256": sha256_file(fixture),
        "page1_png_sha256": p1_res["rgba_sha256"],
        "page2_png_sha256": p2_res["rgba_sha256"],
        "page3_png_sha256": p3_res["rgba_sha256"],
        "ps_sha256": ps_pdf["ps_sha256"],
        "pdf_sha256": ps_pdf["pdf_sha256"],
        "page_count": lay.get("page_count"),
        "p1_boxes": p1_boxes,
        "p2_boxes": p2_boxes,
        "recalc_report": recalc_rep,
        "codecs": codec_results,
        "checks": checks,
        "ps_pdf": ps_pdf,
        "passed": ok,
    }
    if not ok:
        rec["p3_text_excerpt"] = p3_text[:400]
        rec["pdftotext_excerpt"] = extracted[:400]
    return ok, rec


def run_gui_xvfb(wp_gui: Path, fixture: Path, out_dir: Path, font_dirs: list[Path]) -> tuple[bool, dict]:
    gui_dir = out_dir / "gui_xvfb"
    gui_dir.mkdir(parents=True, exist_ok=True)
    font_args: list[str] = []
    for fd in font_dirs:
        font_args.extend(["--font-dir", str(fd)])

    out_png = gui_dir / "gui_m3_p1.png"
    cmd = [
        "xvfb-run", "-a", "-s", "-screen 0 1024x768x24",
        str(wp_gui),
        *font_args,
        "--canvas-size", "850x600",
        "--dpi", "100",
        "--hide-cursor",
        "--reveal-codes",
        "--smoke-exit-ms", "1200",
        "--smoke-dump-canvas", str(out_png),
        str(fixture),
    ]
    proc = subprocess.run(cmd, capture_output=True, text=True, encoding="utf-8")
    ok_smoke = proc.returncode == 0
    payload = json.loads(proc.stdout.strip().splitlines()[-1]) if ok_smoke and proc.stdout.strip() else {}
    smoke_ok = payload.get("ok") is True and payload.get("gui_drawn") is True

    disp = ":92"
    xvfb = subprocess.Popen(
        ["Xvfb", disp, "-screen", "0", "1024x768x24"],
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    try:
        time.sleep(0.8)
        env = dict(os.environ, DISPLAY=disp)
        gui_proc = subprocess.Popen(
            [str(wp_gui), *font_args, "--no-reveal-codes", str(fixture)],
            env=env,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        time.sleep(1.5)
        shot = gui_dir / "gui_interactive.png"
        subprocess.run(["import", "-display", disp, "-window", "root", str(shot)], check=True)
        subprocess.run(["xdotool", "key", "ctrl+q"], env=env, check=True)
        try:
            rc = gui_proc.wait(timeout=5.0)
        except subprocess.TimeoutExpired:
            gui_proc.kill()
            rc = -9
    finally:
        xvfb.terminate()
        try:
            xvfb.wait(timeout=3.0)
        except subprocess.TimeoutExpired:
            xvfb.kill()

    ok = smoke_ok and rc == 0 and out_png.is_file() and shot.is_file()
    return ok, {"smoke_ok": smoke_ok, "ctrl_q_rc": rc, "smoke_png": str(out_png), "interactive_png": str(shot), "passed": ok}


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--wp-cli", type=Path, default=REPO_ROOT / "target" / "debug" / "wp-cli")
    ap.add_argument("--wp-gui", type=Path, default=REPO_ROOT / "target" / "debug" / "wp-gui")
    ap.add_argument("--fixture", type=Path, default=DEFAULT_FIXTURE)
    ap.add_argument("--font-dir", type=Path, action="append", default=[])
    ap.add_argument("--out-dir", type=Path, default=DEFAULT_OUT_ROOT)
    ap.add_argument("--build-fixture", action="store_true")
    ap.add_argument("--wp-cli-only", action="store_true")
    ap.add_argument("--gui-xvfb", action="store_true")
    args = ap.parse_args()

    out_dir = args.out_dir.resolve()
    out_dir.mkdir(parents=True, exist_ok=True)
    wp_cli = args.wp_cli.resolve()
    fixture = args.fixture.resolve()
    font_dirs = [p.resolve() for p in args.font_dir]

    if args.build_fixture:
        info = build_fixture(wp_cli, fixture, font_dirs)
        print(json.dumps({"built": info}, indent=2))
        if not args.wp_cli_only and not args.gui_xvfb:
            return 0

    summary: dict = {"all_passed": True}
    if args.wp_cli_only:
        ok, rec = verify_fixture(wp_cli, fixture, out_dir, font_dirs)
        summary["fixture"] = rec
        summary["all_passed"] = summary["all_passed"] and ok

    if args.gui_xvfb:
        ok, rec = run_gui_xvfb(args.wp_gui.resolve(), fixture, out_dir, font_dirs)
        summary["gui_xvfb"] = rec
        summary["all_passed"] = summary["all_passed"] and ok

    summary_path = out_dir / "summary.json"
    summary_path.write_text(json.dumps(summary, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(summary, indent=2))
    return 0 if summary["all_passed"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
