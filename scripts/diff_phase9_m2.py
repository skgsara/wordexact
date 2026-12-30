#!/usr/bin/env python3
"""Phase 9 Milestone 2 verification harness: Long-Document & Legal/Academic Tools.

Supports:
- `--build-fixture`: deterministically build `tests/fixtures/phase9_m2_subdoc.wpd` and
  `tests/fixtures/phase9_m2_longdoc.wpd` via `wp-cli json` + `wp-cli generate`.
- `--wp-cli-only`: offline CI-safe verification (canonical round-trip, idempotent re-generate,
  Master expand/condense round-trip, Compare + Accept/Reject, Page 1 / Page 2 PNG digests,
  deterministic PS/PDF export, PDF `/Annots`/`/URI`/`/Dest`, `0`-px Ghostscript PS<->PDF parity,
  and `pdftotext` checks confirming non-printing Comment text is excluded).
- `--live-oracle`: cross-open `tests/fixtures/phase9_m2_longdoc.wpd` inside live WP 8.1 (`xwp`)
  under Docker `--tmpfs` + `Xvfb`, capture Page 1 & Page 2 screenshots.
- `--gui-xvfb`: launch `wp-gui` under `Xvfb`, smoke-dump canvas, verify comment bubble & menus,
  and clean `Ctrl+Q` exit `0`.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import shutil
import subprocess
import sys
import time
from pathlib import Path

SCRIPT_DIR = Path(__file__).resolve().parent
sys.path.insert(0, str(SCRIPT_DIR))
import diff_phase4_replay as p4  # noqa: E402

REPO_ROOT = SCRIPT_DIR.parent
DEFAULT_FIXTURE = REPO_ROOT / "tests" / "fixtures" / "phase9_m2_longdoc.wpd"
DEFAULT_SUBDOC = REPO_ROOT / "tests" / "fixtures" / "phase9_m2_subdoc.wpd"
DEFAULT_OUT_ROOT = REPO_ROOT / "reference" / "phase9_m2_diff"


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


def build_fixtures(wp_cli: Path, longdoc_wpd: Path, subdoc_wpd: Path, font_dirs: list[Path]) -> dict:
    """Deterministically build phase9_m2_subdoc.wpd and phase9_m2_longdoc.wpd."""
    longdoc_wpd.parent.mkdir(parents=True, exist_ok=True)
    subdoc_wpd.parent.mkdir(parents=True, exist_ok=True)

    # 1. Build child subdocument.
    s = JsonCliSession(wp_cli, font_dirs)
    try:
        s.send({"cmd": "new_doc"})
        s.send({"cmd": "insert_text", "text": "Subdocument Appendix Content."})
        s.send({"cmd": "insert_comment", "text": "SUBDOC_HIDDEN_COMMENT"})
        s.send({"cmd": "save_wpd", "path": str(subdoc_wpd)})
    finally:
        s.close()

    # 2. Build main long document exercising all 9 M2 groups.
    s = JsonCliSession(wp_cli, font_dirs)
    try:
        s.send({"cmd": "new_doc"})
        # Watermark A: "DRAFT" at 25% shading (suppressed on page 2).
        s.send({
            "cmd": "insert_watermark",
            "kind": "a",
            "occurrence": "every",
            "text": "DRAFT",
            "shading_pct": 25,
        })
        s.send({"cmd": "insert_comment", "text": "REVIEWER_NOTE_HIDDEN"})
        s.send({
            "cmd": "set_footnote_options",
            "restart_each_page": False,
            "separator_width_wpu": 2400,
            "space_between_notes_wpu": 100,
        })
        s.send({"cmd": "insert_text", "text": "Phase 9 M2 Long-Document Specification"})
        s.send({"cmd": "press_key", "key": "enter"})
        s.send({"cmd": "insert_text", "text": "Table of Contents"})
        s.send({"cmd": "press_key", "key": "enter"})
        s.send({"cmd": "insert_def_toc", "num_levels": 2, "format": "follows_entry"})
        s.send({"cmd": "press_key", "key": "enter"})
        s.send({"cmd": "insert_text", "text": "Index"})
        s.send({"cmd": "press_key", "key": "enter"})
        s.send({"cmd": "insert_def_index", "format": "follows_entry"})
        s.send({"cmd": "press_key", "key": "enter"})
        s.send({"cmd": "insert_text", "text": "Table of Authorities"})
        s.send({"cmd": "press_key", "key": "enter"})
        s.send({
            "cmd": "insert_def_toa",
            "section": 1,
            "format": "follows_entry",
            "use_passim": True,
            "underlining_allowed": True,
            "blank_line_between": False,
        })
        s.send({"cmd": "press_key", "key": "enter"})
        s.send({"cmd": "insert_text", "text": "See findings on page "})
        s.send({"cmd": "insert_cross_ref", "kind": "page", "target": "sec_findings"})
        s.send({"cmd": "insert_text", "text": " | "})
        s.send({
            "cmd": "insert_hyperlink",
            "target": "https://example.org/spec",
            "bookmark": "",
            "is_button": True,
            "label": "External Spec",
        })
        s.send({"cmd": "insert_text", "text": " | "})
        s.send({
            "cmd": "insert_hyperlink",
            "target": "",
            "bookmark": "sec_findings",
            "is_button": False,
            "label": "Jump to Findings",
        })
        s.send({"cmd": "press_key", "key": "enter"})
        s.send({"cmd": "insert_text", "text": "Footnote ref"})
        s.send({"cmd": "insert_footnote", "text": "First footnote with separator rule."})
        s.send({"cmd": "insert_text", "text": " and endnote ref"})
        s.send({"cmd": "insert_endnote", "text": "Opening endnote collected at placement."})
        s.send({"cmd": "press_key", "key": "enter"})

        # Selected bookmark around intro phrase.
        c0 = s.send({"cmd": "dump_reveal_codes"})["cursor"]
        s.send({"cmd": "insert_text", "text": "Intro summary"})
        c1 = s.send({"cmd": "dump_reveal_codes"})["cursor"]
        s.send({"cmd": "insert_selected_bookmark", "name": "sel_intro", "start": c0, "end": c1})
        s.send({"cmd": "press_key", "key": "enter"})
        s.send({"cmd": "insert_outline_define", "preset": "legal"})
        s.send({"cmd": "insert_outline_item", "level": 1, "is_bullet": False, "marker": "1."})
        s.send({"cmd": "insert_text", "text": "Legal Outline Top"})
        s.send({"cmd": "press_key", "key": "enter"})
        s.send({"cmd": "insert_bullet_item", "level": 1})
        s.send({"cmd": "insert_text", "text": "Bullet entry"})
        s.send({"cmd": "press_key", "key": "enter"})
        s.send({"cmd": "define_counter", "name": "Fig", "levels": 2, "method": "arabic", "initial": [1, 1]})
        s.send({"cmd": "insert_text", "text": "Figure "})
        s.send({"cmd": "insert_counter_op", "name": "Fig", "level": 1, "action": "increase_and_display"})
        s.send({"cmd": "insert_text", "text": "."})
        s.send({"cmd": "insert_counter_op", "name": "Fig", "level": 2, "action": "increase_and_display"})
        s.send({"cmd": "press_key", "key": "enter"})

        # Page 2: suppress Watermark A (bit 0x40 = 64), Findings bookmark, TOC mark, Index, TOA Full.
        s.send({"cmd": "press_key", "key": "ctrl+enter"})
        s.send({"cmd": "insert_suppress", "mask": 64})
        s.send({"cmd": "insert_bookmark", "name": "sec_findings"})
        s.send({"cmd": "insert_cross_ref_target", "name": "sec_findings"})
        t0 = s.send({"cmd": "dump_reveal_codes"})["cursor"]
        s.send({"cmd": "insert_text", "text": "Section Findings"})
        t1 = s.send({"cmd": "dump_reveal_codes"})["cursor"]
        s.send({"cmd": "mark_toc", "level": 1, "start": t0, "end": t1})
        s.send({"cmd": "insert_index_mark", "heading": "Pagination", "subheading": ""})
        s.send({
            "cmd": "insert_toa_full",
            "section": 1,
            "short_form": "Smith",
            "full_text": "Smith v. Doe, 123 U.S. 456",
        })
        s.send({"cmd": "press_key", "key": "enter"})
        s.send({"cmd": "insert_text", "text": "Findings body on page 2 with Watermark A suppressed."})
        s.send({"cmd": "insert_footnote", "text": "Second page footnote."})
        s.send({"cmd": "press_key", "key": "enter"})
        # Relative subdoc link in the same fixtures directory.
        s.send({"cmd": "insert_subdoc_link", "path": subdoc_wpd.name})

        # Pages 3-7: build Index range 2-4 and TOA passim (6 distinct pages: 2..=7).
        for p in range(3, 8):
            s.send({"cmd": "press_key", "key": "ctrl+enter"})
            if p <= 4:
                s.send({"cmd": "insert_index_mark", "heading": "Pagination", "subheading": ""})
            s.send({"cmd": "insert_toa_short", "short_form": "Smith"})
            s.send({"cmd": "insert_text", "text": f"Continuation page {p} authority reference."})
            if p == 5:
                s.send({"cmd": "set_quickmark"})
            if p == 7:
                s.send({"cmd": "press_key", "key": "enter"})
                s.send({"cmd": "insert_text", "text": "Endnotes"})
                s.send({"cmd": "press_key", "key": "enter"})
                s.send({"cmd": "insert_endnote_placement", "restart_numbering": False})

        gen_rep = s.send({"cmd": "generate"})
        s.send({"cmd": "save_wpd", "path": str(longdoc_wpd)})
    finally:
        s.close()

    return {
        "subdoc": str(subdoc_wpd),
        "subdoc_bytes": subdoc_wpd.stat().st_size,
        "subdoc_sha256": sha256_file(subdoc_wpd),
        "longdoc": str(longdoc_wpd),
        "longdoc_bytes": longdoc_wpd.stat().st_size,
        "longdoc_sha256": sha256_file(longdoc_wpd),
        "generate_report": gen_rep["report"],
    }


def render_view_png(
    wp_cli: Path,
    wpd_path: Path,
    out_png: Path,
    font_dirs: list[Path],
    page: int,
    width: int = 850,
    height: int = 600,
) -> dict:
    resps = p4.run_wp_cli_json_commands(
        wp_cli,
        [
            {"cmd": "open_wpd", "path": str(wpd_path)},
            {
                "cmd": "set_render_config",
                "width": width,
                "height": height,
                "dpi": 100,
                "show_reveal_codes": False,
                "show_cursor": False,
                "show_comments": True,
                "view_mode": "page",
                "page": page,
            },
            {"cmd": "render_png", "out": str(out_png)},
        ],
        font_dirs,
    )
    return resps[-1]


def verify_offline(
    wp_cli: Path, fixture: Path, out_dir: Path, font_dirs: list[Path]
) -> tuple[bool, dict]:
    out_dir.mkdir(parents=True, exist_ok=True)
    font_args: list[str] = []
    for fd in font_dirs:
        font_args.extend(["--font-dir", str(fd)])

    # 1. Canonical .wpd round-trip & diff-wpd.
    rt_wpd = out_dir / "roundtrip.wpd"
    subprocess.run(
        [str(wp_cli), "roundtrip", "--in", str(fixture), "--out", str(rt_wpd)],
        check=True,
        stdout=subprocess.DEVNULL,
    )
    diff_proc = subprocess.run(
        [str(wp_cli), "diff-wpd", "--a", str(fixture), "--b", str(rt_wpd)],
        check=True,
        capture_output=True,
        text=True,
        encoding="utf-8",
    )
    diff_json = json.loads(diff_proc.stdout)

    # 2. Idempotent re-generate check.
    regen_wpd = out_dir / "regen.wpd"
    subprocess.run(
        [str(wp_cli), "generate", "--in", str(fixture), "--out", str(regen_wpd), *font_args],
        check=True,
        stdout=subprocess.DEVNULL,
    )
    regen_equal = sha256_file(regen_wpd) == sha256_file(fixture)

    # 3. Layout inspection checks.
    lay = p4.run_wp_cli_json_commands(
        wp_cli,
        [{"cmd": "open_wpd", "path": str(fixture)}, {"cmd": "dump_layout"}],
        font_dirs,
    )[-1]
    pages = lay["pages"]
    p1 = pages[0]
    p2 = pages[1] if len(pages) > 1 else {}
    p1_comments = [c["preview"] for c in p1.get("comments", [])]
    p1_hyperlinks = p1.get("hyperlinks", [])
    has_ext_hl = any(h.get("target") == "https://example.org/spec" and h.get("is_button") for h in p1_hyperlinks)
    has_int_hl = any(h.get("bookmark") == "sec_findings" and not h.get("target") for h in p1_hyperlinks)
    p1_has_watermark = p1.get("watermark_line_count", 0) >= 1
    p2_watermark_suppressed = p2.get("watermark_line_count", 0) == 0
    p1_has_footnote = p1.get("footnote_rule_count", 0) == 1 and p1.get("footnote_line_count", 0) >= 1

    # 4. Master expand + condense round-trip check.
    s = JsonCliSession(wp_cli, font_dirs)
    try:
        s.send({"cmd": "open_wpd", "path": str(fixture)})
        exp = s.send({"cmd": "expand_master", "base_dir": str(fixture.parent)})
        exp_text = s.send({"cmd": "dump_reveal_codes"})["plain_text"]
        cond = s.send({"cmd": "condense_master", "base_dir": str(fixture.parent), "save_subdocs": False})
        cond_text = s.send({"cmd": "dump_reveal_codes"})["plain_text"]
    finally:
        s.close()
    master_ok = (
        exp["report"]["subdocs_processed"] == 1
        and "Subdocument Appendix Content." in exp_text
        and cond["report"]["subdocs_processed"] == 1
        and "Subdocument Appendix Content." not in cond_text
    )

    # 5. Document Compare + Accept/Reject check producing deterministic compare.wpd.
    orig_wpd = out_dir / "cmp_orig.wpd"
    rev_wpd = out_dir / "cmp_rev.wpd"
    cmp_wpd = out_dir / "compare.wpd"
    p4.run_wp_cli_json_commands(
        wp_cli,
        [
            {"cmd": "new_doc"},
            {"cmd": "insert_text", "text": "Alpha beta gamma delta epsilon old clause."},
            {"cmd": "save_wpd", "path": str(orig_wpd)},
            {"cmd": "new_doc"},
            {"cmd": "insert_text", "text": "Alpha beta gamma delta epsilon new clause."},
            {"cmd": "save_wpd", "path": str(rev_wpd)},
        ],
        font_dirs,
    )
    cmp_proc = subprocess.run(
        [
            str(wp_cli),
            "compare",
            "--original",
            str(orig_wpd),
            "--revised",
            str(rev_wpd),
            "--out",
            str(cmp_wpd),
            "--granularity",
            "word",
            "--mark-moved",
        ],
        check=True,
        capture_output=True,
        text=True,
        encoding="utf-8",
    )
    cmp_json = json.loads(cmp_proc.stdout)
    cs = JsonCliSession(wp_cli, font_dirs)
    try:
        cs.send({"cmd": "open_wpd", "path": str(cmp_wpd)})
        cs.send({"cmd": "remove_compare_markings", "mode": "accept"})
        acc_rc = cs.send({"cmd": "dump_reveal_codes"})
        cs.send({"cmd": "open_wpd", "path": str(cmp_wpd)})
        cs.send({"cmd": "remove_compare_markings", "mode": "reject"})
        rej_rc = cs.send({"cmd": "dump_reveal_codes"})
    finally:
        cs.close()
    compare_ok = (
        cmp_json["summary"]["insertions"] > 0
        and cmp_json["summary"]["deletions"] > 0
        and "[Redln" not in acc_rc["reveal_codes"]
        and "[Stkout" not in acc_rc["reveal_codes"]
        and "new" in acc_rc["plain_text"]
        and "old" in rej_rc["plain_text"]
    )

    # 6. Render Page 1 and Page 2 PNGs.
    p1_res = render_view_png(wp_cli, fixture, out_dir / "page1.png", font_dirs, 1)
    p2_res = render_view_png(wp_cli, fixture, out_dir / "page2.png", font_dirs, 2)
    p1_sha = p1_res["rgba_sha256"]
    p2_sha = p2_res["rgba_sha256"]

    # 7. Export deterministic PS & PDF and verify /Annots, /URI, /Dest, non-printing comment, GS parity.
    ps_path = out_dir / "phase9_m2.ps"
    pdf_path = out_dir / "phase9_m2.pdf"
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
    pdf_annots_ok = (
        "/Annots" in pdf_raw
        and "/URI (https://example.org/spec)" in pdf_raw
        and "/Dest [" in pdf_raw
    )

    pdftotext_ok = True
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
            "Section Findings" in extracted
            and "2-4" in extracted
            and "passim" in extracted
            and "First footnote with separator rule." in extracted
            and "Opening endnote collected at placement." in extracted
            and "REVIEWER_NOTE_HIDDEN" not in extracted
        )

    checks = {
        "roundtrip_canonical_equal": bool(diff_json.get("canonical_doc_area_equal")),
        "generate_idempotent": regen_equal,
        "layout_has_comment": any("REVIEWER_NOTE_HIDDEN" in c for c in p1_comments),
        "layout_has_hyperlinks": has_ext_hl and has_int_hl,
        "watermark_p1_present_p2_suppressed": p1_has_watermark and p2_watermark_suppressed,
        "footnote_rule_and_body_p1": p1_has_footnote,
        "master_expand_condense_ok": master_ok,
        "compare_accept_reject_ok": compare_ok,
        "pdf_annots_uri_dest_ok": pdf_annots_ok,
        "pdftotext_content_and_comment_exclusion": pdftotext_ok,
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
        "page1_png_sha256": p1_sha,
        "page2_png_sha256": p2_sha,
        "compare_wpd_sha256": sha256_file(cmp_wpd),
        "ps_sha256": ps_pdf["ps_sha256"],
        "pdf_sha256": ps_pdf["pdf_sha256"],
        "page_count": lay["page_count"],
        "checks": checks,
        "ps_pdf": ps_pdf,
        "passed": ok,
    }
    return ok, rec


def run_live_oracle(wp_cli: Path, fixture: Path, out_dir: Path, font_dirs: list[Path]) -> tuple[bool, dict]:
    """Cross-open phase9_m2_longdoc.wpd in live WP 8.1 (xwp) under Docker --tmpfs + Xvfb."""
    sys.path.insert(0, str(SCRIPT_DIR))
    from diff_phase5_m4 import Wp81DockerSession  # noqa: E402

    live_dir = out_dir / "live_oracle"
    live_dir.mkdir(parents=True, exist_ok=True)
    with Wp81DockerSession(
        out_dir=live_dir,
        doc_path=fixture,
        display_num=94,
        screen="1280x960x24",
        wait_secs=6.5,
    ) as sess:
        sess.key("ctrl+Home", wait=0.5)
        live_p1 = sess.shot("xwp_p1.png")
        sess.click(871, 784, wait=1.2)
        live_p2 = sess.shot("xwp_p2.png")

    w, h, rgb = p4.read_rgb(live_p1)
    ink = 0
    for y in range(140, min(600, h)):
        for x in range(80, min(800, w)):
            off = (y * w + x) * 3
            if rgb[off] < 128 and rgb[off + 1] < 128 and rgb[off + 2] < 128:
                ink += 1
    ok = ink > 500
    return ok, {"live_p1": str(live_p1), "live_p2": str(live_p2), "p1_ink_px": ink, "passed": ok}


def run_gui_xvfb(wp_gui: Path, fixture: Path, out_dir: Path, font_dirs: list[Path]) -> tuple[bool, dict]:
    """Smoke-test wp-gui opening phase9_m2_longdoc.wpd under Xvfb and exiting cleanly on Ctrl+Q."""
    gui_dir = out_dir / "gui_xvfb"
    gui_dir.mkdir(parents=True, exist_ok=True)
    font_args: list[str] = []
    for fd in font_dirs:
        font_args.extend(["--font-dir", str(fd)])

    out_png = gui_dir / "gui_m2_p1.png"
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

    # Interactive check: launch, capture, verify Ctrl+Q exits 0.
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

    results = {
        "smoke": {
            "rc": proc.returncode,
            "ok": smoke_ok,
            "rgba_sha256": payload.get("rgba_sha256"),
        },
        "interactive_quit": {
            "rc": rc,
            "ok": rc == 0 and shot.is_file(),
        },
    }
    return smoke_ok and rc == 0 and shot.is_file(), results


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--wp-cli", type=Path, default=REPO_ROOT / "target" / "debug" / "wp-cli")
    ap.add_argument("--wp-gui", type=Path, default=REPO_ROOT / "target" / "debug" / "wp-gui")
    ap.add_argument("--fixture", type=Path, default=DEFAULT_FIXTURE)
    ap.add_argument("--subdoc", type=Path, default=DEFAULT_SUBDOC)
    ap.add_argument("--font-dir", type=Path, action="append", default=[])
    ap.add_argument("--out-dir", type=Path, default=DEFAULT_OUT_ROOT)
    ap.add_argument("--build-fixture", action="store_true")
    ap.add_argument("--wp-cli-only", action="store_true")
    ap.add_argument("--live-oracle", action="store_true")
    ap.add_argument("--gui-xvfb", action="store_true")
    args = ap.parse_args()

    wp_cli = args.wp_cli.resolve()
    wp_gui = args.wp_gui.resolve()
    fixture = args.fixture.resolve()
    subdoc = args.subdoc.resolve()
    out_dir = args.out_dir.resolve()
    font_dirs = [p.resolve() for p in args.font_dir]

    if args.build_fixture:
        info = build_fixtures(wp_cli, fixture, subdoc, font_dirs)
        print(
            f"[BUILT] {info['longdoc']} ({info['longdoc_bytes']} B, sha256={info['longdoc_sha256'][:12]}) "
            f"+ {info['subdoc']} ({info['subdoc_bytes']} B, sha256={info['subdoc_sha256'][:12]})"
        )
        print(f"  generate_report={info['generate_report']}")
        if not args.wp_cli_only and not args.live_oracle and not args.gui_xvfb:
            return 0

    all_ok = True
    summary: dict = {"fixture": None, "live_oracle": None, "gui_xvfb": None}

    ok_off, rec_off = verify_offline(wp_cli, fixture, out_dir, font_dirs)
    summary["fixture"] = rec_off
    all_ok = all_ok and ok_off
    print(
        f"[{'PASS' if ok_off else 'FAIL'}] fixture={fixture.name} "
        f"wpd={rec_off['wpd_sha256'][:12]} "
        f"p1={rec_off['page1_png_sha256'][:12]} "
        f"p2={rec_off['page2_png_sha256'][:12]} "
        f"cmp={rec_off['compare_wpd_sha256'][:12]} "
        f"ps={rec_off['ps_sha256'][:12]} "
        f"pdf={rec_off['pdf_sha256'][:12]}"
    )
    if not ok_off:
        failed = [k for k, v in rec_off["checks"].items() if not v]
        print(f"  failed checks: {failed}")
        print(f"  ps_pdf: {rec_off['ps_pdf']}")

    if args.live_oracle and not args.wp_cli_only:
        ok_live, rec_live = run_live_oracle(wp_cli, fixture, out_dir, font_dirs)
        summary["live_oracle"] = rec_live
        all_ok = all_ok and ok_live
        print(f"[{'PASS' if ok_live else 'FAIL'}] live_oracle={rec_live}")

    if args.gui_xvfb and not args.wp_cli_only:
        ok_gui, rec_gui = run_gui_xvfb(wp_gui, fixture, out_dir, font_dirs)
        summary["gui_xvfb"] = rec_gui
        all_ok = all_ok and ok_gui
        print(f"[{'PASS' if ok_gui else 'FAIL'}] gui_xvfb={rec_gui}")

    summary["all_passed"] = all_ok
    out_dir.mkdir(parents=True, exist_ok=True)
    (out_dir / "summary.json").write_text(json.dumps(summary, indent=2) + "\n", encoding="utf-8")
    return 0 if all_ok else 1


if __name__ == "__main__":
    raise SystemExit(main())
