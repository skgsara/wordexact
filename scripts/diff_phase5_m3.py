#!/usr/bin/env python3
"""Phase 5 Milestone 3 verification harness: PostScript (DSC 3.0) & PDF 1.4 export engine.

Supports:
- `--wp-cli-only`: offline CI-safe verification of
  `tests/fixtures/phase5_m3_export_layout.wpd` across 5 deterministic exports
  (`base14.ps`, `base14.pdf`, `embed.ps`, `embed.pdf`, `subset.pdf`). When
  Ghostscript (`gs`) and Poppler (`pdfinfo`, `pdffonts`, `pdftotext`) are on
  `PATH`, verifies 0-px PS<->PDF raster parity at BOTH 100 DPI and 300 DPI,
  exact Portrait/Landscape/Portrait page dimensions, embedded font flags,
  `/ToUnicode` extraction, and reversed subset ordering.
- Default / `--cross-open-check`: runs all offline checks plus launches live
  WP 8.1 (`xwp`) via Docker `--tmpfs` + `Xvfb` to visually cross-open
  `phase5_m3_export_layout.wpd` (Pages 1-3 + Reveal Codes) and compare live
  WP 8.1 Page 1 screenshots against Ghostscript 100 DPI rasters of wordexact's
  embedded Type 1 PDFs across earlier gate fixtures.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import shutil
import struct
import subprocess
import sys
import time
import zlib
from pathlib import Path

SCRIPT_DIR = Path(__file__).resolve().parent
sys.path.insert(0, str(SCRIPT_DIR))
import diff_phase4_replay as p4  # noqa: E402

REPO_ROOT = SCRIPT_DIR.parent
DEFAULT_FIXTURE = REPO_ROOT / "tests" / "fixtures" / "phase5_m3_export_layout.wpd"
DEFAULT_OUT_ROOT = REPO_ROOT / "reference" / "phase5_m3_diff"
SYSROOT = REPO_ROOT / "reference" / "sysroot"
DOCKER_IMAGE = "debian:bookworm-slim"


def sha256_file(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def read_png_rgb(path: Path) -> tuple[int, int, bytes]:
    """Decode an 8-bit RGB (color type 2) or RGBA (color type 6) non-interlaced PNG."""
    raw = path.read_bytes()
    if raw[:8] != b"\x89PNG\r\n\x1a\n":
        raise ValueError(f"{path} is not a PNG")
    pos = 8
    width = height = bit_depth = color_type = 0
    idat = bytearray()
    while pos < len(raw):
        length = struct.unpack_from(">I", raw, pos)[0]
        ctype = raw[pos + 4 : pos + 8]
        data = raw[pos + 8 : pos + 8 + length]
        pos += 12 + length
        if ctype == b"IHDR":
            width, height, bit_depth, color_type, comp, flt, inter = struct.unpack(">IIBBBBB", data)
            if bit_depth != 8 or comp != 0 or flt != 0 or inter != 0 or color_type not in (2, 6):
                raise ValueError(
                    f"unsupported PNG format in {path}: bd={bit_depth} ct={color_type} il={inter}"
                )
        elif ctype == b"IDAT":
            idat.extend(data)
        elif ctype == b"IEND":
            break
    bpp = 3 if color_type == 2 else 4
    stride = width * bpp
    decompressed = zlib.decompress(bytes(idat))
    out = bytearray(width * height * 3)
    prev = bytearray(stride)
    in_off = 0
    for y in range(height):
        ft = decompressed[in_off]
        in_off += 1
        row = bytearray(decompressed[in_off : in_off + stride])
        in_off += stride
        if ft == 1:
            for i in range(bpp, stride):
                row[i] = (row[i] + row[i - bpp]) & 0xFF
        elif ft == 2:
            for i in range(stride):
                row[i] = (row[i] + prev[i]) & 0xFF
        elif ft == 3:
            for i in range(stride):
                a = row[i - bpp] if i >= bpp else 0
                row[i] = (row[i] + ((a + prev[i]) >> 1)) & 0xFF
        elif ft == 4:
            for i in range(stride):
                a = row[i - bpp] if i >= bpp else 0
                b = prev[i]
                c = prev[i - bpp] if i >= bpp else 0
                p = a + b - c
                pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
                pr = a if (pa <= pb and pa <= pc) else (b if pb <= pc else c)
                row[i] = (row[i] + pr) & 0xFF
        elif ft != 0:
            raise ValueError(f"invalid PNG filter {ft}")
        dst_off = y * width * 3
        if bpp == 3:
            out[dst_off : dst_off + stride] = row
        else:
            for x in range(width):
                s = x * 4
                d = dst_off + x * 3
                out[d : d + 3] = row[s : s + 3]
        prev = row
    return width, height, bytes(out)


def diff_rgb_pixels(a: bytes, b: bytes) -> int:
    if len(a) != len(b):
        return -1
    if a == b:
        return 0
    mv_a = memoryview(a)
    mv_b = memoryview(b)
    diff = 0
    for i in range(0, len(mv_a), 3):
        if mv_a[i] != mv_b[i] or mv_a[i + 1] != mv_b[i + 1] or mv_a[i + 2] != mv_b[i + 2]:
            diff += 1
    return diff


def run_export(
    wp_cli: Path,
    subcmd: str,
    wpd: Path,
    out_path: Path,
    font_dirs: list[Path],
    extra: list[str] | None = None,
) -> dict:
    cmd = [str(wp_cli), subcmd, "--wpd", str(wpd), "--out", str(out_path)]
    for fd in font_dirs:
        cmd.extend(["--font-dir", str(fd)])
    if extra:
        cmd.extend(extra)
    raw = subprocess.check_output(cmd, text=True, encoding="utf-8")
    return json.loads(raw)


def gs_render_pages(gs_exe: str, inp: Path, out_dir: Path, dpi: int) -> list[Path]:
    if out_dir.exists():
        shutil.rmtree(out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    pattern = out_dir / "p_%02d.png"
    # Intentionally omit -dFIXEDMEDIA so mixed Portrait/Landscape pages preserve native size.
    subprocess.run(
        [
            gs_exe,
            "-q",
            "-dBATCH",
            "-dNOPAUSE",
            "-sDEVICE=png16m",
            f"-r{dpi}",
            f"-sOutputFile={pattern}",
            str(inp),
        ],
        check=True,
    )
    return sorted(out_dir.glob("p_*.png"))


def check_gs_pair(
    gs_exe: str,
    ps_path: Path,
    pdf_path: Path,
    work_dir: Path,
    dpi: int,
    expected_sizes: list[tuple[int, int]],
) -> dict:
    ps_pngs = gs_render_pages(gs_exe, ps_path, work_dir / f"ps_{dpi}", dpi)
    pdf_pngs = gs_render_pages(gs_exe, pdf_path, work_dir / f"pdf_{dpi}", dpi)
    sizes_ps: list[list[int]] = []
    sizes_pdf: list[list[int]] = []
    diffs: list[int] = []
    ok = len(ps_pngs) == len(expected_sizes) and len(pdf_pngs) == len(expected_sizes)
    if ok:
        for pp, fp, exp in zip(ps_pngs, pdf_pngs, expected_sizes):
            pw, ph, prgb = read_png_rgb(pp)
            fw, fh, frgb = read_png_rgb(fp)
            sizes_ps.append([pw, ph])
            sizes_pdf.append([fw, fh])
            if (pw, ph) != exp or (fw, fh) != exp:
                ok = False
                diffs.append(-1)
            else:
                d = diff_rgb_pixels(prgb, frgb)
                diffs.append(d)
                if d != 0:
                    ok = False
    return {
        "dpi": dpi,
        "ps_pages": len(ps_pngs),
        "pdf_pages": len(pdf_pngs),
        "sizes_ps": sizes_ps,
        "sizes_pdf": sizes_pdf,
        "expected_sizes": [list(s) for s in expected_sizes],
        "diff_px": diffs,
        "passed": ok,
    }


def parse_pdfinfo_sizes(pdfinfo_exe: str, pdf_path: Path, first: int, last: int) -> tuple[str, list[tuple[float, float]]]:
    txt = subprocess.check_output(
        [pdfinfo_exe, "-f", str(first), "-l", str(last), str(pdf_path)],
        text=True,
        encoding="utf-8",
    )
    sizes: list[tuple[float, float]] = []
    for line in txt.splitlines():
        m = re.match(r"Page\s+\d+\s+size:\s+([0-9.]+)\s+x\s+([0-9.]+)\s+pts", line.strip())
        if m:
            sizes.append((float(m.group(1)), float(m.group(2))))
    return txt, sizes


def verify_offline(wp_cli: Path, fixture: Path, out_dir: Path, font_dirs: list[Path]) -> tuple[bool, dict]:
    out_dir.mkdir(parents=True, exist_ok=True)
    specs = [
        ("base14_ps", "export-ps", out_dir / "base14.ps", out_dir / "base14_repeat.ps", []),
        ("base14_pdf", "export-pdf", out_dir / "base14.pdf", out_dir / "base14_repeat.pdf", []),
        ("embed_ps", "export-ps", out_dir / "embed.ps", out_dir / "embed_repeat.ps", ["--embed-fonts"]),
        (
            "embed_pdf",
            "export-pdf",
            out_dir / "embed.pdf",
            out_dir / "embed_repeat.pdf",
            ["--embed-fonts", "--title", "Phase 5 M3 Export Gate", "--author", "wordexact"],
        ),
        (
            "subset_pdf",
            "export-pdf",
            out_dir / "subset.pdf",
            out_dir / "subset_repeat.pdf",
            ["--embed-fonts", "--pages", "2-3", "--reverse"],
        ),
    ]
    shas: dict[str, str] = {}
    det_checks: dict[str, bool] = {}
    meta: dict[str, dict] = {}
    for key, subcmd, p1, p2, extra in specs:
        r1 = run_export(wp_cli, subcmd, fixture, p1, font_dirs, extra)
        r2 = run_export(wp_cli, subcmd, fixture, p2, font_dirs, extra)
        shas[f"{key}_sha256"] = r1["sha256"]
        det_checks[f"{key}_deterministic"] = r1["sha256"] == r2["sha256"]
        meta[key] = r1

    b14_ps = (out_dir / "base14.ps").read_text(encoding="utf-8")
    emb_ps = (out_dir / "embed.ps").read_text(encoding="utf-8")
    b14_pdf_bytes = (out_dir / "base14.pdf").read_bytes()
    emb_pdf_bytes = (out_dir / "embed.pdf").read_bytes()
    sub_pdf_bytes = (out_dir / "subset.pdf").read_bytes()
    b14_pdf = b14_pdf_bytes.decode("latin1")
    emb_pdf = emb_pdf_bytes.decode("latin1")
    sub_pdf = sub_pdf_bytes.decode("latin1")

    checks: dict[str, bool] = dict(det_checks)
    checks.update(
        {
            "base14_ps_valid": (
                b14_ps.startswith("%!PS-Adobe-3.0\n")
                and "%%Pages: 3\n" in b14_ps
                and "%%PageOrientation: Landscape\n" in b14_ps
                and "<< /PageSize [792.00 612.00] >> setpagedevice\n" in b14_ps
                and "0 0.20 0.60 setrgbcolor\n" in b14_ps
                and " TF\n" in b14_ps
                and b14_ps.endswith("showpage\n%%Trailer\n%%EOF\n")
            ),
            "embed_ps_valid": (
                emb_ps.startswith("%!PS-Adobe-3.0\n")
                and "%%DocumentSuppliedResources: font " in emb_ps
                and "%%BeginResource: font " in emb_ps
                and "%%EndResource\n" in emb_ps
                and "%%PageOrientation: Landscape\n" in emb_ps
                and emb_ps.endswith("showpage\n%%Trailer\n%%EOF\n")
            ),
            "base14_pdf_valid": (
                b14_pdf_bytes.startswith(b"%PDF-1.4\n")
                and b14_pdf_bytes.endswith(b"%%EOF\n")
                and "/Count 3" in b14_pdf
                and "/MediaBox [0 0 792.00 612.00]" in b14_pdf
                and "/PageLabels " in b14_pdf
                and "/Info " in b14_pdf
                and "/CreationDate" not in b14_pdf
            ),
            "embed_pdf_valid": (
                emb_pdf_bytes.startswith(b"%PDF-1.4\n")
                and emb_pdf_bytes.endswith(b"%%EOF\n")
                and "/Count 3" in emb_pdf
                and "/MediaBox [0 0 792.00 612.00]" in emb_pdf
                and "/PageLabels " in emb_pdf
                and "/FontDescriptor " in emb_pdf
                and "/FontFile " in emb_pdf
                and "/Length1 " in emb_pdf
                and "/Length2 " in emb_pdf
                and "/Length3 " in emb_pdf
                and "/ToUnicode " in emb_pdf
                and "/Title (Phase 5 M3 Export Gate)" in emb_pdf
                and "/Author (wordexact)" in emb_pdf
                and "/CreationDate" not in emb_pdf
            ),
            "subset_pdf_valid": (
                sub_pdf_bytes.startswith(b"%PDF-1.4\n")
                and sub_pdf_bytes.endswith(b"%%EOF\n")
                and "/Count 2" in sub_pdf
                and sub_pdf.find("/MediaBox [0 0 612.00 792.00]") < sub_pdf.find("/MediaBox [0 0 792.00 612.00]")
                and meta["subset_pdf"].get("exported_pages") == 2
            ),
        }
    )

    gs_report: dict = {"checked": False}
    gs_exe = shutil.which("gs")
    if gs_exe:
        exp_100 = [(850, 1100), (1100, 850), (850, 1100)]
        exp_300 = [(2550, 3300), (3300, 2550), (2550, 3300)]
        gs_report = {
            "checked": True,
            "base14_100": check_gs_pair(gs_exe, out_dir / "base14.ps", out_dir / "base14.pdf", out_dir / "gs_base14", 100, exp_100),
            "base14_300": check_gs_pair(gs_exe, out_dir / "base14.ps", out_dir / "base14.pdf", out_dir / "gs_base14", 300, exp_300),
            "embed_100": check_gs_pair(gs_exe, out_dir / "embed.ps", out_dir / "embed.pdf", out_dir / "gs_embed", 100, exp_100),
            "embed_300": check_gs_pair(gs_exe, out_dir / "embed.ps", out_dir / "embed.pdf", out_dir / "gs_embed", 300, exp_300),
        }
        for k in ("base14_100", "base14_300", "embed_100", "embed_300"):
            checks[f"gs_{k}_0px"] = gs_report[k]["passed"]

    poppler_report: dict = {"checked": False}
    pdfinfo_exe = shutil.which("pdfinfo")
    pdffonts_exe = shutil.which("pdffonts")
    pdftotext_exe = shutil.which("pdftotext")
    if pdfinfo_exe and pdffonts_exe and pdftotext_exe:
        info_txt, emb_sizes = parse_pdfinfo_sizes(pdfinfo_exe, out_dir / "embed.pdf", 1, 3)
        _, sub_sizes = parse_pdfinfo_sizes(pdfinfo_exe, out_dir / "subset.pdf", 1, 2)
        fonts_txt = subprocess.check_output(
            [pdffonts_exe, str(out_dir / "embed.pdf")], text=True, encoding="utf-8"
        )
        font_rows = []
        for line in fonts_txt.splitlines()[2:]:
            toks = line.split()
            if len(toks) >= 8:
                # Format: name Type 1 encoding emb sub uni obj gen
                font_rows.append({"name": toks[0], "emb": toks[-5], "uni": toks[-3]})
        extracted = subprocess.check_output(
            [pdftotext_exe, "-enc", "UTF-8", str(out_dir / "embed.pdf"), "-"], text=True, encoding="utf-8"
        )
        expected_strs = [
            "WordExact PostScript & PDF Export Gate",
            "wordexact Phase 5 M3",
            "PostScript & PDF 1.4 Export Gate",
            "Landscape Sheet",
            "Portrait Restored",
            "€",
            "—",
            "–",
            "“",
            "”",
            "‘",
            "’",
            "™",
            "©",
            "®",
            "•",
            "…",
            "«",
            "»",
            "£",
            "¥",
            "¢",
            "§",
            "¶",
            "é",
            "ß",
        ]
        missing_strs = [s for s in expected_strs if s not in extracted]
        poppler_report = {
            "checked": True,
            "embed_sizes": [list(s) for s in emb_sizes],
            "subset_sizes": [list(s) for s in sub_sizes],
            "title_ok": "Title:           Phase 5 M3 Export Gate" in info_txt or "Phase 5 M3 Export Gate" in info_txt,
            "author_ok": "wordexact" in info_txt,
            "font_rows": font_rows,
            "missing_text": missing_strs,
        }
        checks["pdfinfo_embed_sizes"] = (
            "Pages:           3" in info_txt
            and len(emb_sizes) == 3
            and emb_sizes[0] == (612.0, 792.0)
            and emb_sizes[1] == (792.0, 612.0)
            and emb_sizes[2] == (612.0, 792.0)
            and poppler_report["title_ok"]
            and poppler_report["author_ok"]
        )
        checks["pdfinfo_subset_sizes"] = (
            len(sub_sizes) == 2
            and sub_sizes[0] == (612.0, 792.0)
            and sub_sizes[1] == (792.0, 612.0)
        )
        checks["pdffonts_all_embedded_unicode"] = (
            len(font_rows) >= 1 and all(r["emb"] == "yes" and r["uni"] == "yes" for r in font_rows)
        )
        checks["pdftotext_winansi"] = len(missing_strs) == 0

    all_ok = all(checks.values())
    rec = {
        "fixture": str(fixture),
        "wpd_sha256": sha256_file(fixture),
        **shas,
        "checks": checks,
        "gs": gs_report,
        "poppler": poppler_report,
        "passed": all_ok,
    }
    return all_ok, rec


class Wp81DockerSession:
    """Self-contained live WP 8.1 (`xwp`) session under Docker `--tmpfs` + `Xvfb`."""

    def __init__(self, doc_path: Path, out_dir: Path, display_num: int = 96, screen: str = "1280x960x24", wait_secs: float = 5.5):
        self.doc_path = doc_path.resolve()
        self.out_dir = out_dir.resolve()
        self.display_num = display_num
        self.screen = screen
        self.wait_secs = wait_secs
        self.container = f"wordexact_m3_{os.getpid()}_{display_num}"
        self.xvfb_proc: subprocess.Popen | None = None
        self.env = dict(os.environ, DISPLAY=f":{display_num}")

    def __enter__(self) -> "Wp81DockerSession":
        self.out_dir.mkdir(parents=True, exist_ok=True)
        fp = (
            "/usr/share/fonts/X11/misc,/usr/share/fonts/X11/75dpi,/usr/share/fonts/X11/100dpi,"
            f"/usr/share/fonts/X11/Type1,{SYSROOT}/usr/lib/wp8/shlib10/fonts,"
            f"{SYSROOT}/usr/X11R6/lib/X11/fonts/Type1"
        )
        log = open(self.out_dir / f"xvfb_{self.display_num}.log", "w", encoding="utf-8")
        self.xvfb_proc = subprocess.Popen(
            ["Xvfb", f":{self.display_num}", "-screen", "0", self.screen, "-ac", "-fp", fp],
            stdout=log,
            stderr=subprocess.STDOUT,
        )
        time.sleep(1.0)
        uid_gid = f"{os.getuid()}:{os.getgid()}"
        doc_name = self.doc_path.name
        cmd = [
            "docker", "run", "-d", "--rm", "--name", self.container,
            "--user", uid_gid,
            "-v", "/tmp/.X11-unix:/tmp/.X11-unix",
            "-v", f"{SYSROOT}/lib/ld-linux.so.1.9.11:/lib/ld-linux.so.1:ro",
            "-v", f"{SYSROOT}/usr/lib/wp8:/usr/lib/wp8",
            "-v", f"{SYSROOT}/usr/lib/libc5-compat:/usr/lib/libc5-compat:ro",
            "-v", f"{SYSROOT}/usr/X11R6:/usr/X11R6:ro",
            "-v", f"{self.out_dir}:/out",
            "-v", f"{self.doc_path}:/in/{doc_name}:ro",
            "--tmpfs", "/work:rw,mode=1777",
            "--tmpfs", "/home/wp:rw,mode=1777",
            "-e", f"DISPLAY=:{self.display_num}",
            "-e", "HOME=/home/wp", "-e", "LANG=C", "-e", "LC_ALL=C",
            "-e", "PATH=/usr/lib/wp8/wpbin:/usr/lib/wp8/shbin10:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin",
            "-e", "LD_LIBRARY_PATH=/usr/lib/wp8/wpbin:/usr/lib/wp8/shlib10:/usr/lib/libc5-compat:/lib:/usr/lib",
            "-w", "/work",
            DOCKER_IMAGE,
            "sh", "-c",
            'cp "$1" "/work/$2" && chmod u+w "/work/$2" && exec /usr/lib/wp8/wpbin/xwp -display "$3" "/work/$2"',
            "_", f"/in/{doc_name}", doc_name, f":{self.display_num}",
        ]
        subprocess.run(cmd, check=True, stdout=subprocess.DEVNULL)
        time.sleep(self.wait_secs)
        return self

    def __exit__(self, *_exc) -> None:
        subprocess.run(["docker", "rm", "-f", self.container], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        if self.xvfb_proc is not None:
            self.xvfb_proc.terminate()
            try:
                self.xvfb_proc.wait(timeout=3)
            except subprocess.TimeoutExpired:
                self.xvfb_proc.kill()

    def click(self, x: int, y: int, wait: float = 0.4) -> None:
        subprocess.run(["xdotool", "mousemove", str(x), str(y), "click", "1"], env=self.env, check=True)
        time.sleep(wait)

    def key(self, spec: str, wait: float = 0.5) -> None:
        subprocess.run(["xdotool", "key", spec], env=self.env, check=True)
        time.sleep(wait)

    def type_text(self, text: str, wait: float = 0.3) -> None:
        subprocess.run(["xdotool", "type", "--delay", "30", text], env=self.env, check=True)
        time.sleep(wait)

    def shot(self, name: str) -> Path:
        p = self.out_dir / name
        subprocess.run(["import", "-window", "root", str(p)], env=self.env, check=True)
        return p


def run_live_oracle(wp_cli: Path, fixture: Path, out_dir: Path, font_dirs: list[Path]) -> dict:
    if not (SYSROOT / "usr/lib/wp8/wpbin/xwp").is_file() or not shutil.which("docker") or not shutil.which("Xvfb"):
        return {"skipped": True, "reason": "live WP 8.1 sysroot/docker/Xvfb unavailable"}
    gs_exe = shutil.which("gs")
    live_dir = out_dir / "live_oracle"
    live_dir.mkdir(parents=True, exist_ok=True)

    # 1. Cross-open tests/fixtures/phase5_m3_export_layout.wpd (Pages 1-3 + Reveal Codes).
    xdir = live_dir / "cross_open"
    xdir.mkdir(parents=True, exist_ok=True)
    with Wp81DockerSession(fixture, xdir, display_num=96, screen="1280x960x24", wait_secs=6.0) as wp:
        # Click body line 1 ("WordExact", below Header A at y=203..218) to avoid Header A subdocument
        # focus and WP 8.1 Shadow Cursor [Hd Left Ind] whitespace click artifacts.
        wp.click(108, 248, wait=0.4)
        # Force WP 8.1 lazy background pagination across all 3 pages before capturing Page 1.
        wp.key("ctrl+End", wait=1.2)
        wp.key("ctrl+Home", wait=0.6)
        wp.key("ctrl+Home", wait=0.6)
        wp.shot("p1_live.png")
        wp.key("alt+F3", wait=0.8)
        wp.shot("p1_reveal.png")
        wp.key("alt+F3", wait=0.6)
        # Navigate to Page 2 (Landscape) and Page 3 (Portrait) via vertical scrollbar Next Page (▼) button.
        wp.click(871, 784, wait=1.0)
        wp.shot("p2_live.png")
        wp.click(871, 784, wait=1.0)
        wp.shot("p3_live.png")

    shots = sorted(p.name for p in xdir.glob("*.png"))

    # 2. Compare wordexact embedded-PDF 100 DPI rasters vs live xwp Page 1 screenshots across fixtures.
    vis_fixtures = [
        ("phase2_gate", REPO_ROOT / "tests" / "fixtures" / "phase2_gate.wpd", 90, 520),
        ("phase5_multipage", REPO_ROOT / "tests" / "fixtures" / "phase5_multipage.wpd", 90, 480),
        ("phase5_m2", REPO_ROOT / "tests" / "fixtures" / "phase5_m2_tables_cols_styles.wpd", 90, 480),
        ("phase5_m3", fixture, 90, 500),
    ]
    visual_cmp: dict[str, dict] = {}
    if gs_exe:
        for tag, wpd_p, y_lo, y_hi in vis_fixtures:
            if not wpd_p.is_file():
                continue
            fdir = live_dir / f"vis_{tag}"
            fdir.mkdir(parents=True, exist_ok=True)
            if tag == "phase5_m3":
                live_png = xdir / "p1_live.png"
            else:
                with Wp81DockerSession(wpd_p, fdir, display_num=96, screen="1024x768x24", wait_secs=5.5) as wp:
                    wp.click(108, 205, wait=0.4)
                    wp.key("ctrl+Home", wait=0.6)
                    wp.key("ctrl+Home", wait=0.6)
                    live_png = wp.shot("live_p1.png")
            pdf_out = fdir / f"{tag}_embed.pdf"
            run_export(wp_cli, "export-pdf", wpd_p, pdf_out, font_dirs, ["--embed-fonts"])
            gs_pages = gs_render_pages(gs_exe, pdf_out, fdir / "gs_100", 100)
            # Crop live xwp screenshot document area (CROP_W x CROP_H + CROP_X + CROP_Y)
            crop_live = fdir / "live_crop.png"
            subprocess.run(
                ["convert", str(live_png), "-crop", f"{p4.CROP_W}x{p4.CROP_H}+{p4.CROP_X}+{p4.CROP_Y}", "+repage", str(crop_live)],
                check=True,
            )
            crop_pdf = fdir / "pdf_crop.png"
            subprocess.run(
                ["convert", str(gs_pages[0]), "-crop", f"{p4.CROP_W}x{p4.CROP_H}+0+0", "+repage", str(crop_pdf)],
                check=True,
            )
            rw, rh, ref_rgb = p4.read_rgb(crop_live)
            _, _, got_rgb = p4.read_rgb(crop_pdf)
            s0 = max(0, y_lo) * rw * 3
            s1 = min(rh, y_hi) * rw * 3
            metrics = p4.black_ink_metrics(rw, max(0, min(rh, y_hi) - max(0, y_lo)), ref_rgb[s0:s1], got_rgb[s0:s1])
            visual_cmp[tag] = {
                "f1_1px": metrics["f1_1px"],
                "precision_1px": metrics["precision_1px"],
                "recall_1px": metrics["recall_1px"],
                "ref_ink_px": metrics["ref_ink_px"],
                "got_ink_px": metrics["got_ink_px"],
                "passed": metrics["f1_1px"] >= 0.70,
            }

    return {
        "skipped": False,
        "cross_open_shots": shots,
        "cross_open_ok": all((xdir / s).is_file() and (xdir / s).stat().st_size > 0 for s in ["p1_live.png", "p1_reveal.png", "p2_live.png", "p3_live.png"]),
        "visual_vs_embed_pdf": visual_cmp,
    }


def main() -> int:
    ap = argparse.ArgumentParser(description="Phase 5 Milestone 3 PS/PDF export verification harness")
    ap.add_argument("--wp-cli", type=Path, default=p4.default_wp_cli_path())
    ap.add_argument("--fixture", type=Path, default=DEFAULT_FIXTURE)
    ap.add_argument("--font-dir", type=Path, action="append", default=[])
    ap.add_argument("--out-dir", type=Path, default=DEFAULT_OUT_ROOT)
    ap.add_argument("--wp-cli-only", action="store_true")
    ap.add_argument("--cross-open-check", action="store_true")
    args = ap.parse_args()

    out_dir = args.out_dir.resolve()
    out_dir.mkdir(parents=True, exist_ok=True)
    font_dirs = [p.resolve() for p in args.font_dir]
    wp_cli = args.wp_cli.resolve()
    fixture = args.fixture.resolve()

    fix_ok, fix_rec = verify_offline(wp_cli, fixture, out_dir / "fixture", font_dirs)
    print(
        f"[{'PASS' if fix_ok else 'FAIL'}] fixture={fixture.name} "
        f"wpd={fix_rec['wpd_sha256'][:12]} "
        f"b14ps={fix_rec['base14_ps_sha256'][:12]} "
        f"b14pdf={fix_rec['base14_pdf_sha256'][:12]} "
        f"embps={fix_rec['embed_ps_sha256'][:12]} "
        f"embpdf={fix_rec['embed_pdf_sha256'][:12]} "
        f"subpdf={fix_rec['subset_pdf_sha256'][:12]}"
    )
    if fix_rec["gs"].get("checked"):
        for k in ("base14_100", "base14_300", "embed_100", "embed_300"):
            r = fix_rec["gs"][k]
            print(f"  [GS] {k}: diff_px={r['diff_px']} sizes={r['sizes_pdf']} passed={r['passed']}")
    if fix_rec["poppler"].get("checked"):
        pop = fix_rec["poppler"]
        print(
            f"  [POPPLER] embed_sizes={pop['embed_sizes']} subset_sizes={pop['subset_sizes']} "
            f"fonts={len(pop['font_rows'])} missing_text={pop['missing_text']}"
        )
    if not fix_ok:
        failed = [k for k, v in fix_rec["checks"].items() if not v]
        print(f"  failed_checks={failed}")

    summary: dict = {
        "mode": "wp-cli-only" if args.wp_cli_only else "live",
        "fixture": fix_rec,
        "all_passed": fix_ok,
    }

    if not args.wp_cli_only or args.cross_open_check:
        if not args.wp_cli_only:
            live_rec = run_live_oracle(wp_cli, fixture, out_dir, font_dirs)
            summary["live"] = live_rec
            if not live_rec.get("skipped"):
                print(f"  [{'PASS' if live_rec['cross_open_ok'] else 'FAIL'}] cross_open shots={live_rec['cross_open_shots']}")
                for tag, vr in live_rec["visual_vs_embed_pdf"].items():
                    print(
                        f"  [VIS-PDF] {tag}: f1_1px={vr['f1_1px']} prec={vr['precision_1px']} "
                        f"rec={vr['recall_1px']} ink={vr['ref_ink_px']}/{vr['got_ink_px']}"
                    )
                summary["all_passed"] = summary["all_passed"] and live_rec["cross_open_ok"]

    (out_dir / "summary.json").write_text(json.dumps(summary, indent=2) + "\n", encoding="utf-8")
    return 0 if summary["all_passed"] else 1


if __name__ == "__main__":
    sys.exit(main())
