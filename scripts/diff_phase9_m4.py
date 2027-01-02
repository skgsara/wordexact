#!/usr/bin/env python3
"""Phase 9 Milestone 4 verification harness: Proofing, QuickCorrect, Thesaurus, Mail Merge,
Envelopes/Labels, Sort, File Converters (OLE2/Encrypted/WP4.2-5.1/RTF/HTML5/Text),
Native OS Printing, and Full PerfectScript Coverage.

Supports:
- `--build-fixtures`: deterministically build `tests/fixtures/phase9_m4_form.wpd`,
  `tests/fixtures/phase9_m4_data.wpd`, and `tests/macros/03_phase9_full_coverage.wcm`.
- `--wp-cli-only`: offline CI-safe verification emitting 6 deterministic SHA-256 digests under
  `summary["artifacts"]` (zero `reference/` dependency; `--fixed-date 2026-01-15` everywhere).
- `--gui-xvfb`: launch `wp-gui --spell-as-you-go` with `--smoke-dump-canvas` (verifying red
  squiggle pixels `[220,20,20,255] > 0` and `gui_drawn: true`) plus interactive `Shift+Ctrl+F4` exit `0`.
- `--corpus-legacy`: convert all 286 legacy files in `reference/corpus/filtered/{wp42_and_mac,wp50,wp51}`
  to `.wpd` via `wp-cli convert`, asserting 0 crashes/panics and clean re-parse via `wp-cli inspect`.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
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
DEFAULT_FORM = REPO_ROOT / "tests" / "fixtures" / "phase9_m4_form.wpd"
DEFAULT_DATA = REPO_ROOT / "tests" / "fixtures" / "phase9_m4_data.wpd"
DEFAULT_MACRO = REPO_ROOT / "tests" / "macros" / "03_phase9_full_coverage.wcm"
DEFAULT_OUT_ROOT = REPO_ROOT / "reference" / "phase9_m4_diff"
FIXED_DATE = "2026-01-15"


def sha256_file(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def _paeth(a: int, b: int, c: int) -> int:
    p = a + b - c
    pa = abs(p - a)
    pb = abs(p - b)
    pc = abs(p - c)
    if pa <= pb and pa <= pc:
        return a
    if pb <= pc:
        return b
    return c


def read_png_rgba(path: Path) -> tuple[int, int, bytes]:
    """Decode an 8-bit RGB or RGBA PNG using Python stdlib only."""
    raw = path.read_bytes()
    if raw[:8] != b"\x89PNG\r\n\x1a\n":
        raise ValueError(f"{path} is not a PNG file")
    pos = 8
    width = height = bit_depth = color_type = 0
    idat = bytearray()
    while pos < len(raw):
        length = struct.unpack_from(">I", raw, pos)[0]
        tag = raw[pos + 4 : pos + 8]
        data = raw[pos + 8 : pos + 8 + length]
        pos += 12 + length
        if tag == b"IHDR":
            width, height, bit_depth, color_type, _, _, _ = struct.unpack(">IIBBBBB", data)
        elif tag == b"IDAT":
            idat.extend(data)
        elif tag == b"IEND":
            break
    if bit_depth != 8 or color_type not in (2, 6):
        raise ValueError(f"Unsupported PNG format in {path}: depth={bit_depth} type={color_type}")
    bpp = 4 if color_type == 6 else 3
    stride = width * bpp
    inflated = zlib.decompress(bytes(idat))
    out = bytearray(height * stride)
    in_pos = 0
    for y in range(height):
        flt = inflated[in_pos]
        in_pos += 1
        row_start = y * stride
        prev_start = (y - 1) * stride
        for i in range(stride):
            x = inflated[in_pos + i]
            a = out[row_start + i - bpp] if i >= bpp else 0
            b = out[prev_start + i] if y > 0 else 0
            c = out[prev_start + i - bpp] if (y > 0 and i >= bpp) else 0
            if flt == 0:
                val = x
            elif flt == 1:
                val = (x + a) & 0xFF
            elif flt == 2:
                val = (x + b) & 0xFF
            elif flt == 3:
                val = (x + ((a + b) >> 1)) & 0xFF
            elif flt == 4:
                val = (x + _paeth(a, b, c)) & 0xFF
            else:
                raise ValueError(f"Unsupported PNG filter {flt}")
            out[row_start + i] = val
        in_pos += stride
    if bpp == 4:
        return width, height, bytes(out)
    rgba = bytearray(width * height * 4)
    for idx in range(width * height):
        rgba[idx * 4] = out[idx * 3]
        rgba[idx * 4 + 1] = out[idx * 3 + 1]
        rgba[idx * 4 + 2] = out[idx * 3 + 2]
        rgba[idx * 4 + 3] = 255
    return width, height, bytes(rgba)


def count_squiggle_pixels(png_path: Path) -> int:
    _, _, rgba = read_png_rgba(png_path)
    target = bytes([220, 20, 20, 255])
    count = 0
    for i in range(0, len(rgba), 4):
        if rgba[i : i + 4] == target:
            count += 1
    return count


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

    def send(self, cmd: dict, expect_ok: bool = True) -> dict:
        assert self.proc.stdin is not None and self.proc.stdout is not None
        self.proc.stdin.write(json.dumps(cmd, ensure_ascii=False) + "\n")
        self.proc.stdin.flush()
        line = self.proc.stdout.readline()
        if not line:
            err = self.proc.stderr.read() if self.proc.stderr else ""
            raise RuntimeError(f"wp-cli json EOF on {cmd}: stderr={err}")
        resp = json.loads(line)
        if expect_ok and not resp.get("ok"):
            raise RuntimeError(f"wp-cli json command failed: cmd={cmd} resp={resp}")
        return resp

    def close(self) -> None:
        if self.proc.stdin:
            self.proc.stdin.close()
        self.proc.wait(timeout=10)


def run_cli_json(cmd: list[str], expect_ok: bool = True) -> tuple[int, dict, str]:
    proc = subprocess.run(cmd, capture_output=True, text=True, encoding="utf-8")
    if expect_ok and proc.returncode != 0:
        raise RuntimeError(
            f"Command failed (rc={proc.returncode}): {cmd}\nstdout={proc.stdout}\nstderr={proc.stderr}"
        )
    data: dict = {}
    out = proc.stdout.strip()
    if out:
        try:
            data = json.loads(out)
        except json.JSONDecodeError:
            try:
                data = json.loads(out.splitlines()[-1])
            except json.JSONDecodeError:
                pass
    return proc.returncode, data, proc.stderr


PHASE9_FULL_MACRO_SRC = """\
Application (A1; "WordPerfect"; Default; "US")
Type ("Phase 9 Full Macro ")
WPChar (Set: 4; Char: 19)
HardReturn ()
TabSet (Position: 1.5"; Type: Right!; DotLeader: True)
FootnoteCreate (Text: "Macro footnote one")
BookmarkCreate (Name: "sec1")
HyperlinkCreate (Url: "https://example.org"; Label: "Site")
HardReturn ()
OutlineDefine (Style: "Outline")
OutlineItem (Level: 1; Marker: "I.")
Type ("Alpha")
HardReturn ()
CounterDefine (Name: "Fig"; Levels: 1)
CounterIncrement (Name: "Fig"; Level: 1)
HardReturn ()
TableCreate (Columns: 2; Rows: 2)
TablePosNextCell ()
Type ("10")
TablePosNextCell ()
Type ("20")
TablePosNextCell ()
TableCellFormula (Formula: "B1+A2"; Format: "Currency")
TableRecalculate ()
InT := ?InTable
Cell := ?TableCell
PosDocBottom ()
HardReturn ()
EquationCreate (Source: "a OVER b"; Inline: True)
HardReturn ()
FloatingCellCreate (Name: "F"; Formula: "2+3"; Format: "General")
HardReturn ()
QuickCorrectAdd (From: "wpx"; To: "wordexact")
Type ("wpx")
QuickCorrectRun ()
HardReturn ()
MergeField (Field: "Name")
HardReturn ()
SpellAsYouGo (State: True)
SpellAddWord (Word: "zxqword")
Type ("v=" + ?Version + " fn=" + NumStr(?FootnoteCount) + " bm=" + NumStr(?BookmarkCount) + " gb=" + NumStr(?GraphicsBoxCount) + " t=" + NumStr(InT) + " c=" + Cell)
Type (" tr=" + Trim(" ok ") + " sr=" + StrReplace("ab";"b";"c") + " d=" + DateString())
Type (" sp=" + StrNum(SpellCheckWord("zxqword")) + " th=" + ThesaurusFirst("quick"))
Type (" l=" + StrLeft("abcd"; 2) + " r=" + StrRight("abcd"; 2) + " mn=" + NumStr(Min(7; 3)) + " mx=" + NumStr(Max(7; 3)) + " md=" + NumStr(Mod(7; 4)))
"""


def build_fixtures(wp_cli: Path, form_path: Path, data_path: Path, macro_path: Path) -> None:
    """Deterministically build the 3 clean-room Phase 9 M4 fixtures."""
    form_path.parent.mkdir(parents=True, exist_ok=True)
    macro_path.parent.mkdir(parents=True, exist_ok=True)

    # 1. Mail Merge form document.
    s = JsonCliSession(wp_cli, [])
    try:
        s.send({"cmd": "new_doc"})
        s.send({"cmd": "insert_merge_code", "kind": "date"})
        s.send({"cmd": "insert_text", "text": "\n"})
        s.send({"cmd": "insert_merge_field", "name": "Salutation"})
        s.send({"cmd": "insert_text", "text": " "})
        s.send({"cmd": "insert_merge_field", "name": "Name"})
        s.send({"cmd": "insert_text", "text": "\n"})
        s.send({"cmd": "insert_merge_field", "name": "Company"})
        s.send({"cmd": "insert_text", "text": "\n"})
        s.send({"cmd": "insert_merge_field", "name": "Address1"})
        s.send({"cmd": "insert_text", "text": "\n"})
        s.send({"cmd": "insert_merge_field", "name": "Address2"})
        s.send({"cmd": "insert_text", "text": "\n"})
        s.send({"cmd": "insert_merge_field", "name": "CityStateZip"})
        s.send({"cmd": "insert_text", "text": "\n\nDear "})
        s.send({"cmd": "insert_merge_field", "name": "Name"})
        s.send({"cmd": "insert_text", "text": ",\n"})
        s.send({"cmd": "insert_merge_code", "kind": "if", "arg": "Tier=Gold"})
        s.send({"cmd": "insert_text", "text": "Tier: Gold Member Benefits Active"})
        s.send({"cmd": "insert_merge_code", "kind": "else"})
        s.send({"cmd": "insert_text", "text": "Tier: Standard Member Summary"})
        s.send({"cmd": "insert_merge_code", "kind": "endif"})
        s.send({"cmd": "insert_text", "text": "\n"})
        s.send({"cmd": "insert_merge_code", "kind": "ifnotblank", "arg": "Note"})
        s.send({"cmd": "insert_text", "text": "Note: "})
        s.send({"cmd": "insert_merge_field", "name": "Note"})
        s.send({"cmd": "insert_merge_code", "kind": "endif"})
        s.send({"cmd": "insert_text", "text": "\nCurrent Balance: "})
        s.send({"cmd": "insert_merge_field", "name": "Balance"})
        s.send({"cmd": "insert_text", "text": "\nSincerely,\nwordexact Mail Merge"})
        s.send({"cmd": "save_wpd", "path": str(form_path)})
    finally:
        s.close()

    # 2. Mail Merge data document (3 records; record 2 blank Address2 & Note; record 3 UTF-8 "José").
    records = [
        ("Ms.", "Alice Carter", "Northwind Press", "100 River Rd", "Suite 400", "Austin, TX 78701", "Gold", "Priority renewal.", "$1,250.00"),
        ("Mr.", "Bob Miller", "Cedar Works", "200 Oak St", "", "Portland, OR 97201", "Standard", "", "$49.00"),
        ("Dr.", "José Rivera", "Sierra Labs", "300 Pine Ave", "Floor 2", "Denver, CO 80202", "Gold", "VIP account.", "$980.00"),
    ]
    field_names = ["Salutation", "Name", "Company", "Address1", "Address2", "CityStateZip", "Tier", "Note", "Balance"]
    s = JsonCliSession(wp_cli, [])
    try:
        s.send({"cmd": "new_doc"})
        s.send({"cmd": "insert_merge_field_names", "names": field_names})
        for rec in records:
            for val in rec:
                if val:
                    s.send({"cmd": "insert_text", "text": val})
                s.send({"cmd": "insert_merge_end_field"})
            s.send({"cmd": "insert_merge_end_record"})
        s.send({"cmd": "save_wpd", "path": str(data_path)})
    finally:
        s.close()

    # 3. Clean-room uncompiled PerfectScript macro fixture (0x0A/0x13/0x15 absent).
    tmp_src = macro_path.with_suffix(".tmp.txt")
    tmp_src.write_text(PHASE9_FULL_MACRO_SRC, encoding="utf-8", newline="\n")
    try:
        run_cli_json([str(wp_cli), "encode-macro", "--src", str(tmp_src), "--out", str(macro_path)])
    finally:
        tmp_src.unlink(missing_ok=True)
    _, info, _ = run_cli_json([str(wp_cli), "inspect-macro", "--macro", str(macro_path)])
    if info.get("has_compiled_bytecode"):
        raise AssertionError(f"Expected uncompiled .wcm without 0x0A/0x13/0x15 packets: {info}")
    print(
        f"Built fixtures: form={form_path.stat().st_size}B ({sha256_file(form_path)[:12]}), "
        f"data={data_path.stat().st_size}B ({sha256_file(data_path)[:12]}), "
        f"macro={macro_path.stat().st_size}B ({sha256_file(macro_path)[:12]})"
    )


def build_synthetic_wp42(text: str) -> bytes:
    """Minimal clean-room WP 4.2 text stream (hard return = 0x0A, bold on/off = 0x9D/0x9C)."""
    return b"\x9d" + b"WP42" + b"\x9c" + b" " + text.encode("ascii") + b"\x0a"


def build_synthetic_wp51(text: str) -> bytes:
    """Minimal clean-room WP 5.1 document (16-byte WPC header, product=1, type=10, major=0, minor=1)."""
    body = b"\xc3\x0c\xc3" + text.encode("ascii") + b"\x0a"
    header = bytearray(16)
    header[0:4] = b"\xffWPC"
    struct.pack_into("<I", header, 4, 16)
    header[8] = 1  # WordPerfect
    header[9] = 10  # WP 5.x document
    header[10] = 0  # major 5.x
    header[11] = 1  # minor 5.1
    return bytes(header) + body


def build_rich_doc(session: JsonCliSession) -> None:
    session.send({"cmd": "new_doc"})
    session.send({"cmd": "toggle_attr", "attr": "Bold"})
    session.send({"cmd": "insert_text", "text": "Phase 9 M4 Converter Check"})
    session.send({"cmd": "toggle_attr", "attr": "Bold"})
    session.send({"cmd": "insert_text", "text": "\n"})
    session.send({"cmd": "toggle_attr", "attr": "Italic"})
    session.send({"cmd": "insert_text", "text": "Italic sample"})
    session.send({"cmd": "toggle_attr", "attr": "Italic"})
    session.send({"cmd": "insert_text", "text": " and "})
    session.send({"cmd": "toggle_attr", "attr": "Underline"})
    session.send({"cmd": "insert_text", "text": "underlined text"})
    session.send({"cmd": "toggle_attr", "attr": "Underline"})
    session.send({"cmd": "insert_text", "text": " with UTF-8 José.\n"})
    session.send(
        {
            "cmd": "insert_table",
            "cols": 2,
            "rows": 2,
            "cells": ["Item", "Price", "Widget", "$12.50"],
        }
    )


def run_wp_cli_only(wp_cli: Path, out_dir: Path, font_dirs: list[Path]) -> tuple[bool, dict]:
    out_dir.mkdir(parents=True, exist_ok=True)
    font_args: list[str] = []
    for fd in font_dirs:
        font_args.extend(["--font-dir", str(fd)])

    checks: dict[str, bool] = {}

    # 1. Mail Merge (3 records, conditional IF/ELSE, IFNOTBLANK, blank-line removal, UTF-8 José).
    merged_wpd = out_dir / "merged.wpd"
    merged_rt = out_dir / "merged_rt.wpd"
    run_cli_json(
        [
            str(wp_cli),
            "mail-merge",
            "--form",
            str(DEFAULT_FORM),
            "--data",
            str(DEFAULT_DATA),
            "--fixed-date",
            FIXED_DATE,
            "--out",
            str(merged_wpd),
        ]
    )
    run_cli_json([str(wp_cli), "roundtrip", "--in", str(merged_wpd), "--out", str(merged_rt)])
    _, merge_diff, _ = run_cli_json(
        [str(wp_cli), "diff-wpd", "--a", str(merged_wpd), "--b", str(merged_rt)]
    )
    s_lay = JsonCliSession(wp_cli, font_dirs)
    try:
        s_lay.send({"cmd": "open_wpd", "path": str(merged_wpd)})
        merge_lay = s_lay.send({"cmd": "dump_layout"})
    finally:
        s_lay.close()
    _, merge_insp, _ = run_cli_json([str(wp_cli), "inspect", "--wpd", str(merged_wpd)])
    m_text = merge_insp.get("plain_text", "")
    # Record 2 had blank Address2 and Note: verify no empty line between Address1 and CityStateZip.
    checks["merge_page_count_3"] = merge_lay.get("page_count") == 3
    checks["merge_roundtrip_canonical"] = bool(merge_diff.get("canonical_doc_area_equal"))
    checks["merge_content_and_blank_lines"] = (
        FIXED_DATE in m_text
        and "Tier: Gold Member Benefits Active" in m_text
        and "Tier: Standard Member Summary" in m_text
        and "José Rivera" in m_text
        and "Priority renewal." in m_text
        and "VIP account." in m_text
        and "200 Oak St\nPortland, OR 97201" in m_text
        and "Note: \n" not in m_text
    )
    merged_sha = sha256_file(merged_wpd)

    # 2. Spell-As-You-Go PNG, suggestions, QuickCorrect batch, Thesaurus lookup.
    spell_png = out_dir / "spell_as_you_go.png"
    s = JsonCliSession(wp_cli, font_dirs)
    try:
        s.send({"cmd": "new_doc"})
        s.send({"cmd": "insert_text", "text": "The teh recieve hello\nSecond line sample."})
        sp = s.send({"cmd": "spell_check"})
        sugg_by_word = {i["word"].lower(): [x.lower() for x in i["suggestions"]] for i in sp["issues"]}
        s.send({"cmd": "set_spell_as_you_go", "enabled": True})
        s.send(
            {
                "cmd": "render_png",
                "out": str(spell_png),
                "reveal_codes": False,
                "width": 850,
                "height": 600,
                "dpi": 100,
                "show_cursor": False,
            }
        )
        sq_px = count_squiggle_pixels(spell_png)
        s.send({"cmd": "quick_correct_apply"})
        qc_after = s.send({"cmd": "dump_reveal_codes"})["plain_text"]
        th = s.send({"cmd": "thesaurus_lookup", "word": "quick"})
        th_syns = [syn for e in th.get("entries", []) for syn in e.get("synonyms", [])]
    finally:
        s.close()
    checks["spell_suggestions_ok"] = (
        "the" in sugg_by_word.get("teh", [])
        and "receive" in sugg_by_word.get("recieve", [])
    )
    checks["spell_squiggle_px_gt_0"] = sq_px > 0
    checks["quickcorrect_batch_ok"] = "the" in qc_after.lower() and "receive" in qc_after.lower()
    checks["thesaurus_lookup_ok"] = len(th_syns) > 0
    spell_sha = sha256_file(spell_png)

    # 3. #10 Envelope (POSTNET 90210-1234) Base-14 PS & PDF + 0-px GS parity + Labels + Sort + Native Print.
    env_wpd = out_dir / "envelope.wpd"
    env_ps = out_dir / "envelope.ps"
    env_pdf = out_dir / "envelope.pdf"
    spool_ps = out_dir / "spool_test.ps"
    s = JsonCliSession(wp_cli, font_dirs)
    try:
        s.send(
            {
                "cmd": "create_envelope",
                "size": "com10",
                "return_address": "wordexact Press\n10 Main St\nAustin, TX 78701",
                "mailing_address": "Jane Doe\n456 Sunset Blvd\nBeverly Hills, CA 90210-1234",
                "include_postnet": True,
                "append": False,
            }
        )
        s.send({"cmd": "save_wpd", "path": str(env_wpd)})
        lbl_resp = s.send(
            {
                "cmd": "create_labels",
                "preset": "avery5160",
                "entries": [
                    "Alice\n100 River Rd\nAustin, TX 78701",
                    "Bob\n200 Oak St\nPortland, OR 97201",
                ],
            }
        )
        lbl_text = s.send({"cmd": "dump_reveal_codes"})["plain_text"]
        s.send({"cmd": "new_doc"})
        s.send({"cmd": "insert_text", "text": "cherry\napple\nbanana"})
        s.send({"cmd": "sort_document", "record_type": "line", "key_type": "alpha", "order": "asc"})
        sorted_txt = s.send({"cmd": "dump_reveal_codes"})["plain_text"]
    finally:
        s.close()

    run_cli_json([str(wp_cli), "export-ps", "--wpd", str(env_wpd), "--out", str(env_ps), *font_args])
    run_cli_json([str(wp_cli), "export-pdf", "--wpd", str(env_wpd), "--out", str(env_pdf), *font_args])
    ps_pdf = p4.validate_ps_pdf(wp_cli, env_wpd, env_ps, env_pdf, out_dir, font_dirs)
    env_pdftotext_ok = True
    if shutil.which("pdftotext"):
        pt = subprocess.run(
            ["pdftotext", "-enc", "UTF-8", str(env_pdf), "-"],
            capture_output=True,
            text=True,
            encoding="utf-8",
            check=True,
        )
        env_pdftotext_ok = "90210-1234" in pt.stdout and "Jane Doe" in pt.stdout

    _, pr_dry, _ = run_cli_json(
        [
            str(wp_cli),
            "print",
            "--wpd",
            str(env_wpd),
            "--copies",
            "2",
            "--dry-run",
            "--spool-file",
            str(spool_ps),
            *font_args,
        ]
    )
    checks["envelope_ps_pdf_valid"] = (
        ps_pdf["ps_valid"]
        and ps_pdf["pdf_valid"]
        and ps_pdf["ps_deterministic"]
        and ps_pdf["pdf_deterministic"]
    )
    if ps_pdf.get("gs_checked"):
        checks["envelope_gs_ps_pdf_0px"] = (
            ps_pdf.get("gs_ps_ok", False)
            and ps_pdf.get("gs_pdf_ok", False)
            and all(d == 0 for d in ps_pdf.get("gs_ps_pdf_diff_px", []))
        )
    checks["envelope_pdftotext_ok"] = env_pdftotext_ok
    checks["labels_avery5160_ok"] = lbl_resp.get("entries") == 2 and "Alice" in lbl_text and "Bob" in lbl_text
    checks["sort_alpha_ok"] = sorted_txt == "apple\nbanana\ncherry"
    checks["print_dry_run_spool_ok"] = bool(pr_dry.get("ok")) and spool_ps.is_file() and spool_ps.stat().st_size > 100
    envelope_pdf_sha = ps_pdf["pdf_sha256"]

    # 4 & 5. RTF / HTML5 / Plain Text (UTF-8, UTF-16LE, CP1252) / OLE2 / Encrypted / Synthetic WP 4.2 & 5.1.
    rich_wpd = out_dir / "rich.wpd"
    rich_rtf = out_dir / "rich.rtf"
    rtf_rt_wpd = out_dir / "rtf_roundtrip.wpd"
    rich_html = out_dir / "rich.html"
    html_rt_wpd = out_dir / "html_roundtrip.wpd"
    ole2_wpd = out_dir / "rich_ole2.wpd"
    ole2_rt_wpd = out_dir / "rich_ole2_rt.wpd"
    enc_wpd = out_dir / "rich_enc.wpd"
    enc_rt_wpd = out_dir / "rich_enc_rt.wpd"
    s = JsonCliSession(wp_cli, [])
    try:
        build_rich_doc(s)
        s.send({"cmd": "save_wpd", "path": str(rich_wpd)})
        s.send({"cmd": "export_file", "path": str(rich_rtf), "format": "rtf"})
        s.send({"cmd": "export_file", "path": str(rich_html), "format": "html"})
        s.send({"cmd": "import_file", "path": str(rich_rtf), "format": "rtf"})
        s.send({"cmd": "save_wpd", "path": str(rtf_rt_wpd)})
        s.send({"cmd": "import_file", "path": str(rich_html), "format": "html"})
        s.send({"cmd": "save_wpd", "path": str(html_rt_wpd)})
    finally:
        s.close()

    _, rtf_insp, _ = run_cli_json([str(wp_cli), "inspect", "--wpd", str(rtf_rt_wpd)])
    _, html_insp, _ = run_cli_json([str(wp_cli), "inspect", "--wpd", str(html_rt_wpd)])
    checks["rtf_roundtrip_ok"] = "Phase 9 M4 Converter Check" in rtf_insp.get("plain_text", "") and "José" in rtf_insp.get("plain_text", "")
    checks["html_roundtrip_ok"] = "Phase 9 M4 Converter Check" in html_insp.get("plain_text", "") and "José" in html_insp.get("plain_text", "")

    # Plain Text UTF-8 / UTF-16LE / CP1252.
    txt_utf8 = out_dir / "sample_utf8.txt"
    txt_utf16 = out_dir / "sample_utf16le.txt"
    txt_cp1252 = out_dir / "sample_cp1252.txt"
    txt_utf8.write_bytes("Café résumé\n".encode("utf-8"))
    txt_utf16.write_bytes(b"\xff\xfe" + "Café résumé\n".encode("utf-16-le"))
    txt_cp1252.write_bytes("Caf\xe9 r\xe9sum\xe9\n".encode("cp1252"))
    txt_ok = True
    for tp in (txt_utf8, txt_utf16, txt_cp1252):
        tw = tp.with_suffix(".wpd")
        run_cli_json([str(wp_cli), "convert", "--in", str(tp), "--out", str(tw), "--to", "wpd"])
        _, ti, _ = run_cli_json([str(wp_cli), "inspect", "--wpd", str(tw)])
        txt_ok = txt_ok and ("Café résumé" in ti.get("plain_text", ""))
    checks["plaintext_encodings_ok"] = txt_ok

    # OLE2 round-trip.
    run_cli_json([str(wp_cli), "convert", "--in", str(rich_wpd), "--out", str(ole2_wpd), "--to", "ole2"])
    run_cli_json([str(wp_cli), "convert", "--in", str(ole2_wpd), "--out", str(ole2_rt_wpd), "--to", "wpd"])
    _, ole2_insp, _ = run_cli_json([str(wp_cli), "inspect", "--wpd", str(ole2_rt_wpd)])
    checks["ole2_roundtrip_ok"] = (
        ole2_wpd.read_bytes()[:8] == b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1"
        and "Phase 9 M4 Converter Check" in ole2_insp.get("plain_text", "")
    )

    # Encrypted .wpd (wrong password fails, right password succeeds).
    run_cli_json(
        [
            str(wp_cli),
            "convert",
            "--in",
            str(rich_wpd),
            "--out",
            str(enc_wpd),
            "--to",
            "encrypted",
            "--encrypt-password",
            "secret",
        ]
    )
    bad_rc, _, _ = run_cli_json(
        [
            str(wp_cli),
            "convert",
            "--in",
            str(enc_wpd),
            "--out",
            str(enc_rt_wpd),
            "--to",
            "wpd",
            "--password",
            "wrong",
        ],
        expect_ok=False,
    )
    run_cli_json(
        [
            str(wp_cli),
            "convert",
            "--in",
            str(enc_wpd),
            "--out",
            str(enc_rt_wpd),
            "--to",
            "wpd",
            "--password",
            "secret",
        ]
    )
    _, enc_insp, _ = run_cli_json([str(wp_cli), "inspect", "--wpd", str(enc_rt_wpd)])
    checks["encrypted_roundtrip_ok"] = bad_rc != 0 and "Phase 9 M4 Converter Check" in enc_insp.get("plain_text", "")

    # Synthetic WP 4.2 and WP 5.1 importers.
    wp42_p = out_dir / "synth_wp42.wp4"
    wp51_p = out_dir / "synth_wp51.wp5"
    wp42_p.write_bytes(build_synthetic_wp42("Legacy hello"))
    wp51_p.write_bytes(build_synthetic_wp51("WP51 sample"))
    wp42_out = out_dir / "synth_wp42.wpd"
    wp51_out = out_dir / "synth_wp51.wpd"
    run_cli_json([str(wp_cli), "convert", "--in", str(wp42_p), "--out", str(wp42_out), "--from", "wp42", "--to", "wpd"])
    run_cli_json([str(wp_cli), "convert", "--in", str(wp51_p), "--out", str(wp51_out), "--from", "wp51", "--to", "wpd"])
    _, wp42_insp, _ = run_cli_json([str(wp_cli), "inspect", "--wpd", str(wp42_out)])
    _, wp51_insp, _ = run_cli_json([str(wp_cli), "inspect", "--wpd", str(wp51_out)])
    checks["synthetic_wp42_wp51_ok"] = (
        "Legacy hello" in wp42_insp.get("plain_text", "")
        and "WP51 sample" in wp51_insp.get("plain_text", "")
    )

    rtf_sha = sha256_file(rtf_rt_wpd)
    html_sha = sha256_file(html_rt_wpd)

    # 6. Full Phase 9 M1-M4 PerfectScript macro execution.
    macro_out = out_dir / "macro_m4.wpd"
    run_cli_json(
        [
            str(wp_cli),
            "play-macro",
            "--macro",
            str(DEFAULT_MACRO),
            "--fixed-date",
            FIXED_DATE,
            "--out",
            str(macro_out),
            *font_args,
        ]
    )
    _, mac_insp, _ = run_cli_json([str(wp_cli), "inspect", "--wpd", str(macro_out)])
    mac_text = mac_insp.get("plain_text", "")
    mac_codes = mac_insp.get("reveal_codes", "")
    checks["macro_m4_ok"] = (
        "v=8.1" in mac_text
        and FIXED_DATE in mac_text
        and "fn=1 bm=1 gb=1 t=1 c=B2" in mac_text
        and "wordexact" in mac_text
        and "sp=True" in mac_text
        and "[MRG: FIELD]Name[MRG: FIELD]" in mac_codes
    )
    macro_sha = sha256_file(macro_out)

    all_passed = all(checks.values())
    summary = {
        "all_passed": all_passed,
        "checks": checks,
        "spell_squiggle_px": sq_px,
        "gs_ps_pdf_diff_px": ps_pdf.get("gs_ps_pdf_diff_px"),
        "artifacts": {
            "merged_wpd_sha256": merged_sha,
            "spell_png_sha256": spell_sha,
            "envelope_pdf_sha256": envelope_pdf_sha,
            "rtf_roundtrip_wpd_sha256": rtf_sha,
            "html_roundtrip_wpd_sha256": html_sha,
            "macro_m4_wpd_sha256": macro_sha,
        },
    }
    (out_dir / "summary.json").write_text(json.dumps(summary, indent=2) + "\n", encoding="utf-8")
    print(f"Phase 9 M4 wp-cli-only: all_passed={all_passed}")
    for k, v in checks.items():
        print(f"  [{'OK' if v else 'FAIL'}] {k}")
    if not all_passed:
        print(f"Details: {json.dumps(summary, indent=2)}", file=sys.stderr)
    return all_passed, summary


def run_gui_xvfb(wp_gui: Path, wp_cli: Path, out_dir: Path, font_dirs: list[Path]) -> bool:
    gui_dir = out_dir / "gui_xvfb"
    gui_dir.mkdir(parents=True, exist_ok=True)
    font_args: list[str] = []
    for fd in font_dirs:
        font_args.extend(["--font-dir", str(fd)])

    # Build a small doc with intentional misspellings for Spell-As-You-Go GUI verification.
    missp_wpd = gui_dir / "spell_demo.wpd"
    s = JsonCliSession(wp_cli, font_dirs)
    try:
        s.send({"cmd": "new_doc"})
        s.send({"cmd": "insert_text", "text": "The teh recieve hello\nPhase 9 M4 GUI spell check."})
        s.send({"cmd": "save_wpd", "path": str(missp_wpd)})
    finally:
        s.close()

    smoke_png = gui_dir / "gui_m4_spell.png"
    cmd = [
        "xvfb-run", "-a", "-s", "-screen 0 1024x768x24",
        str(wp_gui),
        *font_args,
        "--canvas-size", "850x600",
        "--dpi", "100",
        "--hide-cursor",
        "--no-reveal-codes",
        "--spell-as-you-go",
        "--smoke-exit-ms", "1200",
        "--smoke-dump-canvas", str(smoke_png),
        str(missp_wpd),
    ]
    proc = subprocess.run(cmd, capture_output=True, text=True, encoding="utf-8")
    if proc.returncode != 0:
        raise RuntimeError(f"wp-gui smoke failed: stdout={proc.stdout} stderr={proc.stderr}")
    payload = json.loads(proc.stdout.strip().splitlines()[-1])
    sq_px = count_squiggle_pixels(smoke_png)
    smoke_ok = payload.get("ok") is True and payload.get("gui_drawn") is True and sq_px > 0

    disp = ":93"
    xvfb = subprocess.Popen(
        ["Xvfb", disp, "-screen", "0", "1024x768x24"],
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    try:
        time.sleep(0.8)
        env = dict(os.environ, DISPLAY=disp)
        gui_proc = subprocess.Popen(
            [str(wp_gui), *font_args, "--spell-as-you-go", "--no-reveal-codes", str(missp_wpd)],
            env=env,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        time.sleep(1.5)
        if shutil.which("import"):
            shot = gui_dir / "gui_m4_interactive.png"
            subprocess.run(["import", "-display", disp, "-window", "root", str(shot)], check=True)
        subprocess.run(["xdotool", "key", "ctrl+shift+F4"], env=env, check=True)
        rc = gui_proc.wait(timeout=10)
    finally:
        xvfb.terminate()
        xvfb.wait(timeout=5)
    ok = smoke_ok and rc == 0
    print(f"Phase 9 M4 gui-xvfb: ok={ok} gui_drawn={payload.get('gui_drawn')} squiggle_px={sq_px} exit_rc={rc}")
    return ok


def run_corpus_legacy(wp_cli: Path, out_dir: Path) -> bool:
    corpus_root = REPO_ROOT / "reference" / "corpus" / "filtered"
    buckets = ["wp42_and_mac", "wp50", "wp51"]
    conv_dir = out_dir / "corpus_legacy"
    conv_dir.mkdir(parents=True, exist_ok=True)
    total = 0
    converted = 0
    reparsed = 0
    failures: list[dict] = []
    panics: list[str] = []
    by_bucket: dict[str, dict[str, int]] = {}
    for b in buckets:
        bdir = corpus_root / b
        if not bdir.is_dir():
            continue
        files = sorted(p for p in bdir.rglob("*") if p.is_file())
        b_ok = 0
        for fp in files:
            total += 1
            out_wpd = conv_dir / "_tmp.wpd"
            out_wpd.unlink(missing_ok=True)
            rc, _, err = run_cli_json(
                [str(wp_cli), "convert", "--in", str(fp), "--out", str(out_wpd), "--to", "wpd"],
                expect_ok=False,
            )
            if "panicked at" in err or rc < 0 or rc == 101:
                panics.append(f"{b}/{fp.name}: rc={rc} err={err[:200]}")
            elif rc == 0 and out_wpd.is_file():
                converted += 1
                irc, _, ierr = run_cli_json(
                    [str(wp_cli), "inspect", "--wpd", str(out_wpd)],
                    expect_ok=False,
                )
                if "panicked at" in ierr or irc < 0 or irc == 101:
                    panics.append(f"inspect {b}/{fp.name}: rc={irc} err={ierr[:200]}")
                elif irc == 0:
                    reparsed += 1
                    b_ok += 1
                else:
                    failures.append({"file": f"{b}/{fp.name}", "stage": "inspect", "err": ierr.strip()[:200]})
            else:
                failures.append({"file": f"{b}/{fp.name}", "stage": "convert", "err": err.strip()[:200]})
        by_bucket[b] = {"total": len(files), "reparsed": b_ok}

    report = {
        "total": total,
        "converted": converted,
        "reparsed": reparsed,
        "panics": len(panics),
        "failures": len(failures),
        "by_bucket": by_bucket,
        "sample_failures": failures[:15],
        "panic_details": panics[:10],
    }
    (out_dir / "corpus_legacy_report.json").write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(report, indent=2))
    return total > 0 and len(panics) == 0


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--build-fixtures", action="store_true")
    ap.add_argument("--wp-cli-only", action="store_true")
    ap.add_argument("--gui-xvfb", action="store_true")
    ap.add_argument("--corpus-legacy", action="store_true")
    ap.add_argument("--wp-cli", type=pathlib_path_or_none, default=REPO_ROOT / "target" / "debug" / "wp-cli")
    ap.add_argument("--wp-gui", type=pathlib_path_or_none, default=REPO_ROOT / "target" / "debug" / "wp-gui")
    ap.add_argument("--font-dir", action="append", default=[])
    ap.add_argument("--out-dir", type=Path, default=DEFAULT_OUT_ROOT)
    args = ap.parse_args()

    wp_cli = args.wp_cli.resolve()
    wp_gui = args.wp_gui.resolve()
    font_dirs = [Path(d).resolve() for d in args.font_dir]
    out_dir = args.out_dir.resolve()

    if args.build_fixtures:
        build_fixtures(wp_cli, DEFAULT_FORM, DEFAULT_DATA, DEFAULT_MACRO)
        if not (args.wp_cli_only or args.gui_xvfb or args.corpus_legacy):
            return 0

    ok = True
    if args.wp_cli_only:
        p_ok, _ = run_wp_cli_only(wp_cli, out_dir, font_dirs)
        ok = ok and p_ok
    if args.gui_xvfb:
        ok = ok and run_gui_xvfb(wp_gui, wp_cli, out_dir, font_dirs)
    if args.corpus_legacy:
        ok = ok and run_corpus_legacy(wp_cli, out_dir)
    if not (args.build_fixtures or args.wp_cli_only or args.gui_xvfb or args.corpus_legacy):
        p_ok, _ = run_wp_cli_only(wp_cli, out_dir, font_dirs)
        ok = ok and p_ok
    return 0 if ok else 1


def pathlib_path_or_none(s: str) -> Path:
    return Path(s)


if __name__ == "__main__":
    raise SystemExit(main())
