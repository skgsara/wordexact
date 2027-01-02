#!/usr/bin/env python3
"""Phase 5 Milestone 4 verification harness: Macros, Preferences, Find/Replace, Case, and Summary (0x12).

Modes:
  --wp-cli-only      Offline deterministic checks (CI-safe, emits 6 SHA-256 digests in summary.json).
  --live-cross-play  Runs offline checks plus live WP 8.1 (`xwp -macro` and cross-open) in Docker + Xvfb.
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

REPO_ROOT = Path(__file__).resolve().parent.parent
SYSROOT = REPO_ROOT / "reference" / "sysroot"
DOCKER_IMAGE = "debian:bookworm-slim"

MACRO_01 = REPO_ROOT / "tests" / "macros" / "01_formatting_and_layout.wcm"
MACRO_02 = REPO_ROOT / "tests" / "macros" / "02_variables_loops_and_editing.wcm"
PROBE_RECORDED = REPO_ROOT / "reference" / "phase5_m4_probes" / "recorded_probe.wcm"
PROBE_SUMMARY_WPD = REPO_ROOT / "reference" / "phase5_m4_probes" / "live_sum" / "with_summary.wpd"
SHIPPED_TRANSPOS = REPO_ROOT / "reference" / "wp81" / "usr" / "lib" / "wp8" / "wpmacros" / "transpos.wcm"
SHIPPED_CAPITAL = REPO_ROOT / "reference" / "wp81" / "usr" / "lib" / "wp8" / "wpmacros" / "capital.wcm"


def default_wp_cli() -> Path:
    name = "wp-cli.exe" if os.name == "nt" else "wp-cli"
    return REPO_ROOT / "target" / "debug" / name


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as fh:
        for chunk in iter(lambda: fh.read(65536), b""):
            h.update(chunk)
    return h.hexdigest()


def write_text_lf(path: Path, text: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("w", encoding="utf-8", newline="\n") as fh:
        fh.write(text)


def run_wp_cli_json(wp_cli: Path, commands: list[dict], font_dirs: list[Path]) -> list[dict]:
    cmd = [str(wp_cli), "json"]
    for fd in font_dirs:
        cmd += ["--font-dir", str(fd)]
    payload = "\n".join(json.dumps(c) for c in commands) + "\n"
    proc = subprocess.run(
        cmd,
        input=payload,
        text=True,
        encoding="utf-8",
        capture_output=True,
    )
    if proc.returncode != 0:
        raise RuntimeError(
            f"wp-cli json failed (rc={proc.returncode}):\nstdout={proc.stdout}\nstderr={proc.stderr}"
        )
    responses = [json.loads(line) for line in proc.stdout.splitlines() if line.strip()]
    if len(responses) != len(commands):
        raise RuntimeError(
            f"wp-cli json response count mismatch: got {len(responses)}, expected {len(commands)}"
        )
    for idx, resp in enumerate(responses):
        if not resp.get("ok"):
            raise RuntimeError(f"wp-cli json cmd[{idx}] ({commands[idx].get('cmd')}) failed: {resp}")
    return responses


def run_play_macro(wp_cli: Path, macro_path: Path, out_wpd: Path, font_dirs: list[Path]) -> dict:
    cmd = [str(wp_cli), "play-macro", "--macro", str(macro_path), "--out", str(out_wpd)]
    for fd in font_dirs:
        cmd += ["--font-dir", str(fd)]
    proc = subprocess.run(cmd, text=True, encoding="utf-8", capture_output=True)
    if proc.returncode != 0:
        raise RuntimeError(
            f"wp-cli play-macro failed (rc={proc.returncode}):\nstdout={proc.stdout}\nstderr={proc.stderr}"
        )
    return json.loads(proc.stdout.strip())


def run_inspect_macro(wp_cli: Path, macro_path: Path) -> dict:
    proc = subprocess.run(
        [str(wp_cli), "inspect-macro", "--macro", str(macro_path)],
        text=True,
        encoding="utf-8",
        capture_output=True,
    )
    if proc.returncode != 0:
        raise RuntimeError(
            f"wp-cli inspect-macro failed (rc={proc.returncode}):\nstdout={proc.stdout}\nstderr={proc.stderr}"
        )
    return json.loads(proc.stdout.strip())


def run_diff_wpd(wp_cli: Path, path_a: Path, path_b: Path, fail_on_diff: bool = False) -> tuple[int, dict]:
    cmd = [str(wp_cli), "diff-wpd", "--a", str(path_a), "--b", str(path_b)]
    if fail_on_diff:
        cmd.append("--fail-on-diff")
    proc = subprocess.run(cmd, text=True, encoding="utf-8", capture_output=True)
    data = json.loads(proc.stdout.strip()) if proc.stdout.strip() else {"raw_stderr": proc.stderr}
    return proc.returncode, data


def run_offline_suite(wp_cli: Path, out_dir: Path, font_dirs: list[Path]) -> tuple[bool, dict]:
    out_dir.mkdir(parents=True, exist_ok=True)
    checks: dict[str, bool] = {}
    details: dict[str, object] = {}

    # 1. 01_formatting_and_layout.wcm determinism + page 1 render
    m1_a = out_dir / "m1_a.wpd"
    m1_b = out_dir / "m1_b.wpd"
    run_play_macro(wp_cli, MACRO_01, m1_a, font_dirs)
    run_play_macro(wp_cli, MACRO_01, m1_b, font_dirs)
    m1_a_sha = sha256_file(m1_a)
    m1_b_sha = sha256_file(m1_b)
    m1_png = out_dir / "m1_page1.png"
    m1_res = run_wp_cli_json(
        wp_cli,
        [
            {"cmd": "open_wpd", "path": str(m1_a)},
            {"cmd": "dump_reveal_codes"},
            {"cmd": "get_state"},
            {
                "cmd": "render_png",
                "out": str(m1_png),
                "width": 850,
                "height": 600,
                "dpi": 100,
                "reveal_codes": False,
                "show_cursor": False,
                "page": 1,
            },
        ],
        font_dirs,
    )
    m1_expected_text = "WordExact Phase 5 M4\nBold Italic Underline\nCentered Line\nSecond Page"  # Tab behind text writes an indent, as in WP
    m1_text = m1_res[1]["plain_text"]
    m1_pages = m1_res[2]["page_count"]
    checks["macro_01_deterministic"] = m1_a_sha == m1_b_sha
    checks["macro_01_text_and_pages"] = m1_text == m1_expected_text and m1_pages == 2
    details["macro_01"] = {
        "plain_text": m1_text,
        "page_count": m1_pages,
        "wpd_sha256": m1_a_sha,
        "png_sha256": sha256_file(m1_png),
    }

    # 2. 02_variables_loops_and_editing.wcm determinism + control flow
    m2_a = out_dir / "m2_a.wpd"
    m2_b = out_dir / "m2_b.wpd"
    run_play_macro(wp_cli, MACRO_02, m2_a, font_dirs)
    run_play_macro(wp_cli, MACRO_02, m2_b, font_dirs)
    m2_a_sha = sha256_file(m2_a)
    m2_b_sha = sha256_file(m2_b)
    m2_res = run_wp_cli_json(
        wp_cli,
        [
            {"cmd": "open_wpd", "path": str(m2_a)},
            {"cmd": "dump_reveal_codes"},
        ],
        font_dirs,
    )
    m2_expected_text = "HELLO total=12\n**OK2"
    m2_expected_codes = "[Open Style: InitialStyle]HELLO total=12[HRt]**OK2"
    m2_text = m2_res[1]["plain_text"]
    m2_codes = m2_res[1]["reveal_codes"]
    checks["macro_02_deterministic"] = m2_a_sha == m2_b_sha
    checks["macro_02_text_and_codes"] = (
        m2_text == m2_expected_text and m2_codes == m2_expected_codes
    )
    details["macro_02"] = {
        "plain_text": m2_text,
        "reveal_codes": m2_codes,
        "wpd_sha256": m2_a_sha,
    }

    # 3. Macro record -> pause -> resume -> stop -> replay parity
    recorded_wcm = out_dir / "recorded.wcm"
    expected_rec_wpd = out_dir / "expected_recorded.wpd"
    replayed_rec_wpd = out_dir / "replayed_recorded.wpd"
    run_wp_cli_json(
        wp_cli,
        [
            {"cmd": "new_doc"},
            {"cmd": "record_macro_start"},
            {"cmd": "insert_text", "text": "Rec "},
            {"cmd": "toggle_attr", "attr": "Bold"},
            {"cmd": "insert_text", "text": "Bold"},
            {"cmd": "toggle_attr", "attr": "Bold"},
            {"cmd": "record_macro_pause"},
            {"cmd": "insert_text", "text": "[SKIPPED]"},
            {"cmd": "record_macro_pause"},
            {"cmd": "press_key", "key": "return"},
            {"cmd": "insert_justification", "mode": "center"},
            {"cmd": "insert_text", "text": "Centered"},
            {"cmd": "insert_tab"},
            {"cmd": "record_macro_stop", "out_wcm": str(recorded_wcm)},
        ],
        font_dirs,
    )
    rec_inspect = run_inspect_macro(wp_cli, recorded_wcm)
    checks["recorded_wcm_inspect"] = (
        rec_inspect.get("parse_ok") is True and rec_inspect.get("has_compiled_bytecode") is False
    )
    rec_wcm_sha = sha256_file(recorded_wcm)

    run_wp_cli_json(
        wp_cli,
        [
            {"cmd": "new_doc"},
            {"cmd": "insert_text", "text": "Rec "},
            {"cmd": "toggle_attr", "attr": "Bold"},
            {"cmd": "insert_text", "text": "Bold"},
            {"cmd": "toggle_attr", "attr": "Bold"},
            {"cmd": "press_key", "key": "return"},
            {"cmd": "insert_justification", "mode": "center"},
            {"cmd": "insert_text", "text": "Centered"},
            {"cmd": "insert_tab"},
            {"cmd": "save_wpd", "path": str(expected_rec_wpd)},
            {"cmd": "new_doc"},
            {"cmd": "play_macro", "path": str(recorded_wcm)},
            {"cmd": "save_wpd", "path": str(replayed_rec_wpd)},
        ],
        font_dirs,
    )
    rec_diff_rc, rec_diff = run_diff_wpd(wp_cli, expected_rec_wpd, replayed_rec_wpd, fail_on_diff=True)
    checks["recorded_replay_diff_clean"] = rec_diff_rc == 0
    details["recorded_macro"] = {
        "wcm_sha256": rec_wcm_sha,
        "source": rec_inspect.get("source"),
        "statement_count": rec_inspect.get("statement_count"),
        "diff_rc": rec_diff_rc,
        "diff": rec_diff,
    }

    # 4. Preferences INI round-trip + render effect
    prefs_ini = out_dir / "prefs.ini"
    prefs_default_png = out_dir / "prefs_default.png"
    prefs_custom_png = out_dir / "prefs_custom.png"

    base_doc_cmds = [
        {"cmd": "new_doc"},
        {"cmd": "insert_text", "text": "Size "},
        {"cmd": "toggle_attr", "attr": "Large"},
        {"cmd": "insert_text", "text": "Large"},
        {"cmd": "toggle_attr", "attr": "Large"},
        {"cmd": "insert_text", "text": " End"},
    ]
    prefs_get_res = run_wp_cli_json(
        wp_cli,
        [
            {"cmd": "get_preferences"},
            *base_doc_cmds,
            {
                "cmd": "render_png",
                "out": str(prefs_default_png),
                "width": 850,
                "height": 600,
                "dpi": 100,
                "reveal_codes": True,
                "show_cursor": False,
            },
        ],
        font_dirs,
    )
    custom_prefs = json.loads(json.dumps(prefs_get_res[0]["preferences"]))
    # ColorScheme::WpBlue RGB values matching crates/wp-core/src/prefs.rs
    custom_prefs["colors"]["scheme"] = "wp_blue"
    custom_prefs["colors"]["doc_bg_rgb"] = [0, 0, 128]
    custom_prefs["colors"]["doc_fg_rgb"] = [255, 255, 255]
    custom_prefs["colors"]["reveal_bg_rgb"] = [0, 0, 102]
    custom_prefs["colors"]["reveal_fg_rgb"] = [255, 255, 204]
    custom_prefs["colors"]["reveal_chip_rgb"] = [51, 51, 153]
    custom_prefs["colors"]["margin_guide_rgb"] = [102, 102, 204]
    custom_prefs["display"]["reveal_show_spaces_as_diamonds"] = False
    custom_prefs["font"]["size_ratios"]["large_pct"] = 140

    run_wp_cli_json(
        wp_cli,
        [
            {"cmd": "set_preferences", "prefs": custom_prefs},
            {"cmd": "save_preferences", "path": str(prefs_ini)},
        ],
        font_dirs,
    )
    ini_bytes = prefs_ini.read_bytes()
    checks["prefs_ini_lf_only"] = b"\r" not in ini_bytes

    reload_res = run_wp_cli_json(
        wp_cli,
        [
            {"cmd": "load_preferences", "path": str(prefs_ini)},
            {"cmd": "get_preferences"},
            *base_doc_cmds,
            {
                "cmd": "render_png",
                "out": str(prefs_custom_png),
                "width": 850,
                "height": 600,
                "dpi": 100,
                "reveal_codes": True,
                "show_cursor": False,
            },
        ],
        font_dirs,
    )
    reloaded_prefs = reload_res[1]["preferences"]
    default_png_sha = sha256_file(prefs_default_png)
    custom_png_sha = sha256_file(prefs_custom_png)
    checks["prefs_ini_roundtrip_eq"] = reloaded_prefs == custom_prefs
    checks["prefs_render_changed"] = custom_png_sha != default_png_sha
    details["preferences"] = {
        "ini_lf_only": b"\r" not in ini_bytes,
        "roundtrip_eq": reloaded_prefs == custom_prefs,
        "default_png_sha256": default_png_sha,
        "custom_png_sha256": custom_png_sha,
    }

    # 5. Document Summary (0x12) + Find/Replace + ConvertCase
    summary_wpd = out_dir / "summary.wpd"
    expected_summary = {
        "descriptive_name": "Phase 5 M4 Gate",
        "descriptive_type": "Test Report",
        "creation_date": {
            "year": 2026,
            "month": 12,
            "day": 30,
            "hour": 12,
            "minute": 0,
            "second": 0,
        },
        "revision_date": None,
        "author": "WordExact Author",
        "typist": "WordExact Typist",
        "subject": "Macros and Preferences",
        "account": "QA-504",
        "keywords": "macro,prefs,summary",
        "abstract_text": "Deterministic 0x12 summary verification.",
    }
    sum_res = run_wp_cli_json(
        wp_cli,
        [
            {"cmd": "new_doc"},
            {"cmd": "insert_text", "text": "alpha beta alpha"},
            {"cmd": "press_key", "key": "return"},
            {"cmd": "find_replace", "find": "alpha", "replace": "gamma", "replace_all": True},
            {"cmd": "convert_case", "mode": "upper", "start": 0, "end": 5},
            {"cmd": "dump_reveal_codes"},
            {"cmd": "set_document_summary", **expected_summary},
            {"cmd": "save_wpd", "path": str(summary_wpd)},
            {"cmd": "new_doc"},
            {"cmd": "open_wpd", "path": str(summary_wpd)},
            {"cmd": "get_document_summary"},
        ],
        font_dirs,
    )
    sum_text = sum_res[5]["plain_text"]
    reloaded_summary = sum_res[10]["summary"]
    sum_wpd_sha = sha256_file(summary_wpd)
    checks["find_replace_and_case"] = sum_text == "GAMMA beta gamma\n"
    checks["document_summary_roundtrip"] = reloaded_summary == expected_summary
    details["summary"] = {
        "plain_text": sum_text,
        "reloaded": reloaded_summary,
        "wpd_sha256": sum_wpd_sha,
    }

    artifacts = {
        "m1_wpd_sha256": m1_a_sha,
        "m1_png_sha256": details["macro_01"]["png_sha256"],
        "m2_wpd_sha256": m2_a_sha,
        "recorded_wcm_sha256": rec_wcm_sha,
        "prefs_png_sha256": custom_png_sha,
        "summary_wpd_sha256": sum_wpd_sha,
    }
    return all(checks.values()), {"checks": checks, "details": details, "artifacts": artifacts}


class Wp81DockerSession:
    """Self-contained live WP 8.1 (`xwp`) session under Docker `--tmpfs` + `Xvfb`."""

    def __init__(
        self,
        out_dir: Path,
        doc_path: Path | None = None,
        macro_path: Path | None = None,
        display_num: int = 97,
        screen: str = "1280x960x24",
        wait_secs: float = 5.5,
    ):
        self.doc_path = doc_path.resolve() if doc_path is not None else None
        self.macro_path = macro_path.resolve() if macro_path is not None else None
        self.out_dir = out_dir.resolve()
        self.display_num = display_num
        self.screen = screen
        self.wait_secs = wait_secs
        self.container = f"wordexact_m4_{os.getpid()}_{display_num}"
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
            ["Xvfb", f":{self.display_num}", "-screen", "0", self.screen, "-dpi", "100", "-ac", "-fp", fp],
            stdout=log,
            stderr=subprocess.STDOUT,
        )
        time.sleep(1.0)
        uid_gid = f"{os.getuid()}:{os.getgid()}"
        cmd = [
            "docker", "run", "-d", "--rm", "--name", self.container,
            "--user", uid_gid,
            "-v", "/tmp/.X11-unix:/tmp/.X11-unix",
            "-v", f"{SYSROOT}/lib/ld-linux.so.1.9.11:/lib/ld-linux.so.1:ro",
            "-v", f"{SYSROOT}/usr/lib/wp8:/usr/lib/wp8",
            "-v", f"{SYSROOT}/usr/lib/libc5-compat:/usr/lib/libc5-compat:ro",
            "-v", f"{SYSROOT}/usr/X11R6:/usr/X11R6:ro",
            "-v", f"{self.out_dir}:/out",
            "--tmpfs", "/work:rw,mode=1777",
            "--tmpfs", "/home/wp:rw,mode=1777",
            "-e", f"DISPLAY=:{self.display_num}",
            "-e", "HOME=/home/wp", "-e", "LANG=C", "-e", "LC_ALL=C",
            "-e", "PATH=/usr/lib/wp8/wpbin:/usr/lib/wp8/shbin10:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin",
            "-e", "LD_LIBRARY_PATH=/usr/lib/wp8/wpbin:/usr/lib/wp8/shlib10:/usr/lib/libc5-compat:/lib:/usr/lib",
            "-w", "/work",
        ]
        setup_parts: list[str] = []
        xwp_args = [f"/usr/lib/wp8/wpbin/xwp", "-display", f":{self.display_num}"]
        if self.doc_path is not None:
            doc_name = self.doc_path.name
            cmd += ["-v", f"{self.doc_path}:/in/{doc_name}:ro"]
            setup_parts.append(f'cp "/in/{doc_name}" "/work/{doc_name}" && chmod u+w "/work/{doc_name}"')
            xwp_args.append(f"/work/{doc_name}")
        if self.macro_path is not None:
            mac_name = self.macro_path.name
            cmd += ["-v", f"{self.macro_path}:/in/{mac_name}:ro"]
            setup_parts.append(f'cp "/in/{mac_name}" "/work/{mac_name}" && chmod u+w "/work/{mac_name}"')
            xwp_args += ["-macro", f"/work/{mac_name}"]
        setup_parts.append("exec " + " ".join(xwp_args))
        cmd += [DOCKER_IMAGE, "sh", "-c", " && ".join(setup_parts)]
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

    def copy_from_work(self, work_name: str, dest: Path) -> bool:
        dest.parent.mkdir(parents=True, exist_ok=True)
        staged = self.out_dir / dest.name
        proc = subprocess.run(
            ["docker", "exec", self.container, "cp", f"/work/{work_name}", f"/out/{dest.name}"],
            capture_output=True,
            text=True,
        )
        if proc.returncode != 0 or not staged.is_file() or staged.stat().st_size == 0:
            return False
        if staged.resolve() != dest.resolve():
            shutil.copy2(staged, dest)
        return dest.is_file() and dest.stat().st_size > 0

    def click(self, x: int, y: int, wait: float = 0.4) -> None:
        subprocess.run(["xdotool", "mousemove", str(x), str(y), "click", "1"], env=self.env, check=True)
        time.sleep(wait)

    def move(self, x: int, y: int, wait: float = 0.35) -> None:
        subprocess.run(["xdotool", "mousemove", str(x), str(y)], env=self.env, check=True)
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


def save_via_wp81_and_extract(
    wp: Wp81DockerSession, work_wpd_name: str, dest_wpd: Path, save_shot_name: str
) -> bool:
    wp.key("ctrl+s", wait=1.0)
    wp.click(300, 224, wait=0.3)
    wp.key("End", wait=0.15)
    subprocess.run(
        ["xdotool", "key", "--repeat", "24", "--delay", "10", "BackSpace"],
        env=wp.env,
        check=True,
    )
    time.sleep(0.2)
    wp.type_text(f"/work/{work_wpd_name}", wait=0.3)
    wp.shot(save_shot_name)
    wp.click(225, 657, wait=1.8)
    return wp.copy_from_work(work_wpd_name, dest_wpd)


def run_live_cross_play(wp_cli: Path, out_dir: Path, font_dirs: list[Path]) -> tuple[bool, dict]:
    if (
        not (SYSROOT / "usr/lib/wp8/wpbin/xwp").is_file()
        or not shutil.which("docker")
        or not shutil.which("Xvfb")
    ):
        return True, {"skipped": True, "reason": "live WP 8.1 sysroot/docker/Xvfb unavailable"}

    live_dir = out_dir / "live"
    live_dir.mkdir(parents=True, exist_ok=True)
    checks: dict[str, bool] = {}
    results: dict[str, object] = {}

    # Live A: 01_formatting_and_layout.wcm
    m1_a = out_dir / "m1_a.wpd"
    live_m1_wpd = live_dir / "live_m1.wpd"
    live_m1_wcm_after = live_dir / "01_formatting_and_layout_after.wcm"
    with Wp81DockerSession(live_dir, macro_path=MACRO_01, display_num=95, wait_secs=7.0) as wp:
        wp.shot("live_m1.png")
        m1_saved = save_via_wp81_and_extract(wp, "live_m1.wpd", live_m1_wpd, "live_m1_save_dlg.png")
        m1_wcm_copied = wp.copy_from_work(MACRO_01.name, live_m1_wcm_after)
    m1_after_inspect = run_inspect_macro(wp_cli, live_m1_wcm_after) if m1_wcm_copied else {}
    m1_compiled = bool(m1_after_inspect.get("has_compiled_bytecode"))
    checks["live_m1_autocompiled"] = m1_compiled
    m1_diff_rc, m1_diff = (
        run_diff_wpd(wp_cli, m1_a, live_m1_wpd) if m1_saved else (-1, {"error": "save failed"})
    )
    checks["live_m1_saved"] = m1_saved
    results["live_a_macro_01"] = {
        "autocompiled": m1_compiled,
        "saved": m1_saved,
        "diff_rc": m1_diff_rc,
        "diff": m1_diff,
    }

    # Live B: wordexact-recorded recorded.wcm
    recorded_wcm = out_dir / "recorded.wcm"
    replayed_rec_wpd = out_dir / "replayed_recorded.wpd"
    live_rec_wpd = live_dir / "live_recorded.wpd"
    live_rec_wcm_after = live_dir / "recorded_after.wcm"
    with Wp81DockerSession(live_dir, macro_path=recorded_wcm, display_num=96, wait_secs=7.0) as wp:
        wp.shot("live_recorded.png")
        rec_saved = save_via_wp81_and_extract(
            wp, "live_recorded.wpd", live_rec_wpd, "live_recorded_save_dlg.png"
        )
        rec_wcm_copied = wp.copy_from_work(recorded_wcm.name, live_rec_wcm_after)
    rec_after_inspect = run_inspect_macro(wp_cli, live_rec_wcm_after) if rec_wcm_copied else {}
    rec_compiled = bool(rec_after_inspect.get("has_compiled_bytecode"))
    checks["live_recorded_autocompiled"] = rec_compiled
    rec_diff_rc, rec_diff = (
        run_diff_wpd(wp_cli, replayed_rec_wpd, live_rec_wpd)
        if rec_saved
        else (-1, {"error": "save failed"})
    )
    checks["live_recorded_saved"] = rec_saved
    results["live_b_recorded"] = {
        "autocompiled": rec_compiled,
        "saved": rec_saved,
        "diff_rc": rec_diff_rc,
        "diff": rec_diff,
    }

    # Live C: reference/phase5_m4_probes/recorded_probe.wcm (if present)
    if PROBE_RECORDED.is_file():
        wp_probe_wpd = live_dir / "wp_recorded_probe.wpd"
        live_probe_wpd = live_dir / "live_recorded_probe.wpd"
        run_play_macro(wp_cli, PROBE_RECORDED, wp_probe_wpd, font_dirs)
        with Wp81DockerSession(live_dir, macro_path=PROBE_RECORDED, display_num=97, wait_secs=7.0) as wp:
            wp.shot("live_recorded_probe.png")
            probe_saved = save_via_wp81_and_extract(
                wp, "live_recorded_probe.wpd", live_probe_wpd, "live_recorded_probe_save_dlg.png"
            )
        probe_diff_rc, probe_diff = (
            run_diff_wpd(wp_cli, wp_probe_wpd, live_probe_wpd)
            if probe_saved
            else (-1, {"error": "save failed"})
        )
        checks["live_probe_saved"] = probe_saved
        results["live_c_recorded_probe"] = {
            "saved": probe_saved,
            "diff_rc": probe_diff_rc,
            "diff": probe_diff,
        }
    else:
        results["live_c_recorded_probe"] = {"skipped": True}

    # Live D: shipped Corel transpos.wcm / capital.wcm and live with_summary.wpd (if present)
    live_d: dict[str, object] = {}
    if SHIPPED_TRANSPOS.is_file():
        tr_res = run_wp_cli_json(
            wp_cli,
            [
                {"cmd": "new_doc"},
                {"cmd": "insert_text", "text": "ab"},
                {"cmd": "play_macro", "path": str(SHIPPED_TRANSPOS)},
                {"cmd": "dump_reveal_codes"},
            ],
            font_dirs,
        )
        tr_text = tr_res[3]["plain_text"]
        checks["shipped_transpos"] = tr_text == "ba"
        live_d["transpos_text"] = tr_text
    if SHIPPED_CAPITAL.is_file():
        cap_res = run_wp_cli_json(
            wp_cli,
            [
                {"cmd": "new_doc"},
                {"cmd": "insert_text", "text": "hello"},
                {"cmd": "play_macro", "path": str(SHIPPED_CAPITAL)},
                {"cmd": "dump_reveal_codes"},
            ],
            font_dirs,
        )
        cap_text = cap_res[3]["plain_text"]
        checks["shipped_capital"] = cap_text == "Hello"
        live_d["capital_text"] = cap_text
    if PROBE_SUMMARY_WPD.is_file():
        ws_res = run_wp_cli_json(
            wp_cli,
            [
                {"cmd": "open_wpd", "path": str(PROBE_SUMMARY_WPD)},
                {"cmd": "get_document_summary"},
            ],
            font_dirs,
        )
        ws_sum = ws_res[1]["summary"]
        ok_ws = ws_sum.get("descriptive_name") == "TestName" and ws_sum.get("descriptive_type") == "TestType"
        checks["live_with_summary_decode"] = ok_ws
        live_d["with_summary"] = ws_sum
    results["live_d_local_assets"] = live_d

    # Live E: cross-open wordexact's summary.wpd in live xwp and open Document Summary dialog
    summary_wpd = out_dir / "summary.wpd"
    with Wp81DockerSession(live_dir, doc_path=summary_wpd, display_num=98, wait_secs=5.5) as wp:
        wp.shot("live_summary_doc.png")
        # Focus document window directly on text ("GAMMA") to avoid Shadow Cursor artifacts.
        wp.click(120, 217, wait=0.4)
        wp.click(22, 16, wait=0.5)
        wp.click(55, 211, wait=0.5)
        wp.shot("live_summary_menu.png")
        wp.click(215, 217, wait=0.9)
        wp.shot("live_summary_dlg.png")
    checks["live_summary_shots"] = (
        (live_dir / "live_summary_doc.png").is_file()
        and (live_dir / "live_summary_dlg.png").is_file()
    )
    results["live_e_summary_cross_open"] = {
        "doc_shot": str(live_dir / "live_summary_doc.png"),
        "dlg_shot": str(live_dir / "live_summary_dlg.png"),
    }

    return all(checks.values()), {"checks": checks, "results": results}


def main() -> int:
    parser = argparse.ArgumentParser(description="Phase 5 Milestone 4 verification harness")
    parser.add_argument("--wp-cli-only", action="store_true", help="Run offline deterministic checks only")
    parser.add_argument("--live-cross-play", action="store_true", help="Also run live WP 8.1 cross-play checks")
    parser.add_argument("--font-dir", action="append", default=[], help="Font directory passed to wp-cli")
    parser.add_argument("--out-dir", default=str(REPO_ROOT / "reference" / "phase5_m4_diff"))
    parser.add_argument("--wp-cli", default=str(default_wp_cli()))
    args = parser.parse_args()

    wp_cli = Path(args.wp_cli).resolve()
    out_dir = Path(args.out_dir).resolve()
    font_dirs = [Path(d).resolve() for d in args.font_dir]

    offline_ok, offline = run_offline_suite(wp_cli, out_dir, font_dirs)
    summary: dict[str, object] = {
        "offline_passed": offline_ok,
        "checks": offline["checks"],
        "details": offline["details"],
        "artifacts": offline["artifacts"],
    }
    all_ok = offline_ok

    if args.live_cross_play and not args.wp_cli_only:
        live_ok, live = run_live_cross_play(wp_cli, out_dir, font_dirs)
        summary["live_passed"] = live_ok
        summary["live"] = live
        all_ok = all_ok and live_ok

    summary["all_passed"] = all_ok
    write_text_lf(out_dir / "summary.json", json.dumps(summary, indent=2) + "\n")
    print(json.dumps({"all_passed": all_ok, "artifacts": offline["artifacts"]}, indent=2))
    if not all_ok:
        print("FAILED checks:", file=sys.stderr)
        for k, v in offline["checks"].items():
            if not v:
                print(f"  offline:{k}", file=sys.stderr)
        if "live" in summary and isinstance(summary["live"], dict):
            for k, v in (summary["live"].get("checks") or {}).items():
                if not v:
                    print(f"  live:{k}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
