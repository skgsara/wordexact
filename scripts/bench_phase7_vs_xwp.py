#!/usr/bin/env python3
"""Phase 7 head-to-head speed & Peak RSS benchmark: wordexact vs native 32-bit xwp.

Runs both binaries inside identical constrained debian:bookworm-slim Docker containers
(--cpus, --memory, --memory-swap, --tmpfs /work, --tmpfs /home/wp) sharing a host Xvfb
display via /tmp/.X11-unix. Measures host /proc/<pid>/status (VmHWM, VmRSS, RssAnon,
RssFile) and /proc/<pid>/stat CPU ms across identical interactive workloads.

All staged binaries, logs, and JSON/Markdown reports stay strictly inside gitignored
reference/phase7_bench/.
"""

from __future__ import annotations

import argparse
import json
import os
import re
import shutil
import statistics
import subprocess
import sys
import threading
import time
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
SYSROOT = REPO_ROOT / "reference" / "sysroot"
DOCKER_IMAGE = "debian:bookworm-slim"

FIXTURE_MULTIPAGE = REPO_ROOT / "tests" / "fixtures" / "phase5_multipage.wpd"
MDI_FIXTURES = [
    REPO_ROOT / "tests" / "fixtures" / "minimal_hello.wpd",
    REPO_ROOT / "tests" / "fixtures" / "margins_and_attrs.wpd",
    REPO_ROOT / "tests" / "fixtures" / "phase2_gate.wpd",
    REPO_ROOT / "tests" / "fixtures" / "phase5_multipage.wpd",
    REPO_ROOT / "tests" / "fixtures" / "phase5_m2_tables_cols_styles.wpd",
]
TYPING_TEXT = (
    "The quick brown fox jumps over the lazy dog while benchmarking WordPerfect 8.1 "
    "against wordexact under 486-class limits."
)
assert len(TYPING_TEXT) == 120, len(TYPING_TEXT)

CLK_TCK = os.sysconf("SC_CLK_TCK")


def find_corel_font_dir() -> Path | None:
    candidates = [
        SYSROOT / "usr" / "X11R6" / "lib" / "X11" / "fonts" / "Type1",
        REPO_ROOT / "reference" / "fonts",
        Path("/usr/share/fonts/X11/Type1"),
    ]
    for c in candidates:
        if c.is_dir() and any(c.glob("*.pfb")):
            return c
    return None


def stage_wordexact(stage_dir: Path, wp_gui: Path, wp_cli: Path | None) -> tuple[str, list[Path]]:
    """Copy wp-gui (and optional wp-cli), ldd-discovered shared libs, and ld-linux into stage_dir."""
    if stage_dir.exists():
        shutil.rmtree(stage_dir)
    stage_dir.mkdir(parents=True, exist_ok=True)
    shutil.copy2(wp_gui, stage_dir / "wp-gui")
    os.chmod(stage_dir / "wp-gui", 0o755)
    bins = [wp_gui]
    if wp_cli and wp_cli.is_file():
        shutil.copy2(wp_cli, stage_dir / "wp-cli")
        os.chmod(stage_dir / "wp-cli", 0o755)
        bins.append(wp_cli)

    copied_libs: dict[str, Path] = {}
    ld_name = "ld-linux-x86-64.so.2"
    for b in bins:
        out = subprocess.check_output(["ldd", str(b)], text=True)
        for line in out.splitlines():
            m = re.search(r"=>\s+(/\S+)", line)
            if m:
                src = Path(m.group(1))
            else:
                m2 = re.match(r"\s*(/\S+ld-linux\S*)", line)
                if not m2:
                    continue
                src = Path(m2.group(1))
                ld_name = src.name
            if src.is_file() and src.name not in copied_libs:
                dst = stage_dir / src.name
                shutil.copy2(src, dst)
                copied_libs[src.name] = dst

    if not (stage_dir / ld_name).is_file():
        for fallback in [Path("/lib64/ld-linux-x86-64.so.2"), Path("/lib/x86_64-linux-gnu/ld-linux-x86-64.so.2")]:
            if fallback.is_file():
                shutil.copy2(fallback, stage_dir / fallback.name)
                ld_name = fallback.name
                break

    return ld_name, sorted(copied_libs.values())


def read_proc_status_kb(pid: int) -> dict[str, int]:
    res = {"vm_hwm_kb": 0, "vm_rss_kb": 0, "rss_anon_kb": 0, "rss_file_kb": 0}
    try:
        text = Path(f"/proc/{pid}/status").read_text()
    except OSError:
        return res
    for line in text.splitlines():
        if line.startswith("VmHWM:"):
            res["vm_hwm_kb"] = int(line.split()[1])
        elif line.startswith("VmRSS:"):
            res["vm_rss_kb"] = int(line.split()[1])
        elif line.startswith("RssAnon:"):
            res["rss_anon_kb"] = int(line.split()[1])
        elif line.startswith("RssFile:"):
            res["rss_file_kb"] = int(line.split()[1])
    return res


def read_proc_cpu_ms(pid: int) -> float:
    try:
        data = Path(f"/proc/{pid}/stat").read_text()
    except OSError:
        return 0.0
    rparen = data.rfind(")")
    if rparen < 0:
        return 0.0
    fields = data[rparen + 2 :].split()
    if len(fields) < 15:
        return 0.0
    utime = int(fields[11])
    stime = int(fields[12])
    return ((utime + stime) / CLK_TCK) * 1000.0


class ProcMonitor:
    """Samples /proc/<pid> in a background thread to capture peak RSS metrics."""

    def __init__(self, pid: int, interval_s: float = 0.02):
        self.pid = pid
        self.interval_s = interval_s
        self.stop_ev = threading.Event()
        self.peak = {"vm_hwm_kb": 0, "vm_rss_kb": 0, "rss_anon_kb": 0, "rss_file_kb": 0}
        self.thread = threading.Thread(target=self._loop, daemon=True)

    def start(self) -> None:
        self.sample_once()
        self.thread.start()

    def sample_once(self) -> None:
        st = read_proc_status_kb(self.pid)
        for k, v in st.items():
            if v > self.peak[k]:
                self.peak[k] = v

    def stop(self) -> dict[str, int]:
        self.sample_once()
        self.stop_ev.set()
        self.thread.join(timeout=1.0)
        self.sample_once()
        return dict(self.peak)

    def _loop(self) -> None:
        while not self.stop_ev.is_set():
            self.sample_once()
            time.sleep(self.interval_s)


def docker_container_pid(name: str, timeout: float = 5.0) -> int:
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        res = subprocess.run(
            ["docker", "inspect", "--format", "{{.State.Pid}}", name],
            capture_output=True,
            text=True,
        )
        if res.returncode == 0:
            s = res.stdout.strip()
            if s.isdigit() and int(s) > 0:
                return int(s)
        time.sleep(0.05)
    return 0


def docker_container_state(name: str) -> dict[str, object]:
    res = subprocess.run(
        ["docker", "inspect", "--format", "{{.State.Running}} {{.State.OOMKilled}} {{.State.ExitCode}}", name],
        capture_output=True,
        text=True,
    )
    if res.returncode != 0:
        return {"running": False, "oom_killed": False, "exit_code": None}
    parts = res.stdout.strip().split()
    return {
        "running": parts[0] == "true",
        "oom_killed": parts[1] == "true" if len(parts) > 1 else False,
        "exit_code": int(parts[2]) if len(parts) > 2 and parts[2].lstrip("-").isdigit() else None,
    }


def wait_for_window(env: dict[str, str], patterns: list[str], cname: str, timeout: float = 30.0) -> str | None:
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        for pat in patterns:
            res = subprocess.run(
                ["xdotool", "search", "--onlyvisible", "--name", pat],
                env=env,
                capture_output=True,
                text=True,
            )
            for line in reversed(res.stdout.splitlines()):
                wid = line.strip()
                if not wid:
                    continue
                geom = subprocess.run(
                    ["xdotool", "getwindowgeometry", "--shell", wid],
                    env=env,
                    capture_output=True,
                    text=True,
                )
                w = 0
                for gline in geom.stdout.splitlines():
                    if gline.startswith("WIDTH="):
                        w = int(gline.split("=", 1)[1])
                if w >= 600:
                    return wid
        st = docker_container_state(cname)
        if not st["running"]:
            return None
        time.sleep(0.05)
    return None


def base_docker_args(cname: str, cpu_cap: float, mem_cap_mb: int, display_num: int, io_dir: Path) -> list[str]:
    return [
        "docker", "run", "-d", "--rm", "--name", cname,
        "--user", f"{os.getuid()}:{os.getgid()}",
        f"--cpus={cpu_cap}",
        f"--memory={mem_cap_mb}m",
        f"--memory-swap={mem_cap_mb}m",
        "--tmpfs", "/work:rw,mode=1777",
        "--tmpfs", "/home/wp:rw,mode=1777",
        "-v", "/tmp/.X11-unix:/tmp/.X11-unix",
        "-v", f"{io_dir}:/io",
        "-e", f"DISPLAY=:{display_num}",
        "-e", "HOME=/home/wp",
        "-e", "LANG=C",
        "-e", "LC_ALL=C",
        "-w", "/work",
    ]


def wordexact_container_cmd(
    cname: str,
    cpu_cap: float,
    mem_cap_mb: int,
    display_num: int,
    io_dir: Path,
    stage_dir: Path,
    ld_name: str,
    font_dir: Path | None,
    app_args: list[str],
    copy_in: list[Path] | None = None,
) -> list[str]:
    cmd = base_docker_args(cname, cpu_cap, mem_cap_mb, display_num, io_dir)
    cmd += ["-v", f"{stage_dir}:/opt/we:ro"]
    for fc_path in ("/etc/fonts", "/usr/share/fonts", "/var/cache/fontconfig"):
        if Path(fc_path).exists():
            cmd += ["-v", f"{fc_path}:{fc_path}:ro"]
    extra_args = []
    if font_dir is not None:
        cmd += ["-v", f"{font_dir}:/opt/fonts:ro"]
        extra_args = ["--font-dir", "/opt/fonts"]
    in_copies = []
    if copy_in:
        for p in copy_in:
            in_copies.append(f'cp "/io/{p.name}" "/work/{p.name}" && chmod u+w "/work/{p.name}"')
    exec_parts = [f"/opt/we/{ld_name}", "--library-path", "/opt/we", "/opt/we/wp-gui", *extra_args, *app_args]
    exec_line = "exec " + " ".join(f'"{a}"' for a in exec_parts)
    sh_script = " && ".join([*in_copies, exec_line]) if in_copies else exec_line
    cmd += [DOCKER_IMAGE, "sh", "-c", sh_script]
    return cmd


def xwp_container_cmd(
    cname: str,
    cpu_cap: float,
    mem_cap_mb: int,
    display_num: int,
    io_dir: Path,
    docs: list[Path] | None = None,
) -> list[str]:
    cmd = base_docker_args(cname, cpu_cap, mem_cap_mb, display_num, io_dir)
    cmd += [
        "-v", f"{SYSROOT}/lib/ld-linux.so.1.9.11:/lib/ld-linux.so.1:ro",
        "-v", f"{SYSROOT}/usr/lib/wp8:/usr/lib/wp8",
        "-v", f"{SYSROOT}/usr/lib/libc5-compat:/usr/lib/libc5-compat:ro",
        "-v", f"{SYSROOT}/usr/X11R6:/usr/X11R6:ro",
        "-e", "PATH=/usr/lib/wp8/wpbin:/usr/lib/wp8/shbin10:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin",
        "-e", "LD_LIBRARY_PATH=/usr/lib/wp8/wpbin:/usr/lib/wp8/shlib10:/usr/lib/libc5-compat:/lib:/usr/lib",
    ]
    in_copies = []
    doc_args = []
    if docs:
        for p in docs:
            in_copies.append(f'cp "/io/{p.name}" "/work/{p.name}" && chmod u+w "/work/{p.name}"')
            doc_args.append(f'"/work/{p.name}"')
    exec_line = f'exec /usr/lib/wp8/wpbin/xwp -display ":{display_num}"'
    if doc_args:
        exec_line += " " + " ".join(doc_args)
    sh_script = " && ".join([*in_copies, exec_line]) if in_copies else exec_line
    cmd += [DOCKER_IMAGE, "sh", "-c", sh_script]
    return cmd


def stop_container(cname: str) -> None:
    subprocess.run(["docker", "rm", "-f", cname], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


def run_interactive_trial(
    engine: str,
    trial_idx: int,
    cpu_cap: float,
    mem_cap_mb: int,
    display_num: int,
    env: dict[str, str],
    io_dir: Path,
    stage_dir: Path | None,
    ld_name: str,
    font_dir: Path | None,
    with_doc: bool,
) -> dict[str, object]:
    cname = f"we_bench_{engine}_{os.getpid()}_{trial_idx}_{int(with_doc)}"
    stop_container(cname)
    doc_list = [FIXTURE_MULTIPAGE] if with_doc else None
    if engine == "wordexact":
        assert stage_dir is not None
        app_args = ["--canvas-size", "850x568", "--hide-cursor"]
        if with_doc:
            app_args.append(f"/work/{FIXTURE_MULTIPAGE.name}")
        cmd = wordexact_container_cmd(
            cname, cpu_cap, mem_cap_mb, display_num, io_dir, stage_dir, ld_name, font_dir, app_args, copy_in=doc_list
        )
        patterns = ["wordexact"]
    else:
        cmd = xwp_container_cmd(cname, cpu_cap, mem_cap_mb, display_num, io_dir, docs=doc_list)
        patterns = ["phase5_multipage", "Document"]

    try:
        t0 = time.monotonic()
        subprocess.run(cmd, check=True, stdout=subprocess.DEVNULL)
        pid = docker_container_pid(cname, timeout=10.0)
        mon = ProcMonitor(pid) if pid > 0 else None
        if mon:
            mon.start()
        wid = wait_for_window(env, patterns, cname, timeout=45.0)
        startup_wall_ms = (time.monotonic() - t0) * 1000.0
        startup_cpu_ms = read_proc_cpu_ms(pid) if pid > 0 else 0.0
        if wid is None:
            st = docker_container_state(cname)
            peak = mon.stop() if mon else {}
            return {
                "ok": False,
                "error": "window did not appear",
                "state": st,
                "peak_rss": peak,
            }

        # Let initial paint settle.
        time.sleep(0.8)
        wtitle_res = subprocess.run(["xdotool", "getwindowname", wid], env=env, capture_output=True, text=True)
        startup_mem = read_proc_status_kb(pid)

        out: dict[str, object] = {
            "ok": True,
            "window_title": wtitle_res.stdout.strip(),
            "startup_wall_ms": round(startup_wall_ms, 2),
            "startup_cpu_ms": round(startup_cpu_ms, 2),
            "startup_mem": startup_mem,
        }

        if with_doc:
            # Focus document canvas area using real pointer events (required by Xt/Motif xwp).
            subprocess.run(["xdotool", "windowraise", wid], env=env, check=False, stderr=subprocess.DEVNULL)
            subprocess.run(["xdotool", "windowfocus", "--sync", wid], env=env, check=False, stderr=subprocess.DEVNULL)
            click_x, click_y = ("108", "260") if engine == "xwp" else ("300", "260")
            subprocess.run(["xdotool", "mousemove", "--window", wid, click_x, click_y, "click", "1"], env=env, check=False)
            time.sleep(0.4)

            # Workload 3: Sustained 120-char typing.
            c0 = read_proc_cpu_ms(pid)
            tw0 = time.monotonic()
            subprocess.run(["xdotool", "type", "--delay", "0", "--clearmodifiers", TYPING_TEXT], env=env, check=False)
            time.sleep(0.5)
            out["typing_120_wall_ms"] = round((time.monotonic() - tw0) * 1000.0, 2)
            out["typing_120_cpu_ms"] = round(max(0.0, read_proc_cpu_ms(pid) - c0), 2)

            # Workload 4: Multi-page scrolling (Page_Down x3, Page_Up x3).
            c0 = read_proc_cpu_ms(pid)
            sw0 = time.monotonic()
            for k in ["Page_Down", "Page_Down", "Page_Down", "Page_Up", "Page_Up", "Page_Up"]:
                subprocess.run(["xdotool", "key", k], env=env, check=False)
                time.sleep(0.15)
            time.sleep(0.4)
            out["scroll_wall_ms"] = round((time.monotonic() - sw0) * 1000.0, 2)
            out["scroll_cpu_ms"] = round(max(0.0, read_proc_cpu_ms(pid) - c0), 2)

            # Workload 5: Reveal Codes toggle (Alt+F3 on & off).
            c0 = read_proc_cpu_ms(pid)
            rw0 = time.monotonic()
            subprocess.run(["xdotool", "key", "alt+F3"], env=env, check=False)
            time.sleep(0.6)
            subprocess.run(["xdotool", "key", "alt+F3"], env=env, check=False)
            time.sleep(0.5)
            out["reveal_toggle_wall_ms"] = round((time.monotonic() - rw0) * 1000.0, 2)
            out["reveal_toggle_cpu_ms"] = round(max(0.0, read_proc_cpu_ms(pid) - c0), 2)

            # Workload 6: Save .wpd via Ctrl+s (inside /work tmpfs).
            c0 = read_proc_cpu_ms(pid)
            sv0 = time.monotonic()
            subprocess.run(["xdotool", "key", "ctrl+s"], env=env, check=False)
            time.sleep(1.0)
            out["save_wpd_wall_ms"] = round((time.monotonic() - sv0) * 1000.0, 2)
            out["save_wpd_cpu_ms"] = round(max(0.0, read_proc_cpu_ms(pid) - c0), 2)
            chk = subprocess.run(
                ["docker", "exec", cname, "stat", "-c", "%s", f"/work/{FIXTURE_MULTIPAGE.name}"],
                capture_output=True,
                text=True,
            )
            out["saved_wpd_bytes"] = int(chk.stdout.strip()) if chk.returncode == 0 and chk.stdout.strip().isdigit() else None

        peak = mon.stop() if mon else {}
        out["peak_rss"] = peak
        out["state"] = docker_container_state(cname)
        return out
    finally:
        stop_container(cname)


def run_wordexact_cli_export(
    cpu_cap: float,
    mem_cap_mb: int,
    display_num: int,
    io_dir: Path,
    stage_dir: Path,
    ld_name: str,
    font_dir: Path | None,
) -> dict[str, object]:
    """Measure constrained wp-cli PDF + PS export of phase5_multipage.wpd."""
    results = {}
    for fmt, subcmd in [("pdf", "export-pdf"), ("ps", "export-ps")]:
        cname = f"we_bench_export_{fmt}_{os.getpid()}"
        stop_container(cname)
        cmd = [
            "docker", "run", "--rm", "--name", cname,
            "--user", f"{os.getuid()}:{os.getgid()}",
            f"--cpus={cpu_cap}",
            f"--memory={mem_cap_mb}m",
            f"--memory-swap={mem_cap_mb}m",
            "--tmpfs", "/work:rw,mode=1777",
            "--tmpfs", "/home/wp:rw,mode=1777",
            "-v", f"{io_dir}:/io",
            "-v", f"{stage_dir}:/opt/we:ro",
        ]
        fargs = []
        if font_dir is not None:
            cmd += ["-v", f"{font_dir}:/opt/fonts:ro"]
            fargs = ["--font-dir", "/opt/fonts"]
        out_file = f"/io/bench_out.{fmt}"
        cmd += [
            DOCKER_IMAGE,
            f"/opt/we/{ld_name}", "--library-path", "/opt/we", "/opt/we/wp-cli",
            subcmd, "--wpd", f"/io/{FIXTURE_MULTIPAGE.name}", "--out", out_file, *fargs,
        ]
        t0 = time.monotonic()
        res = subprocess.run(cmd, capture_output=True, text=True)
        wall_ms = (time.monotonic() - t0) * 1000.0
        out_path = io_dir / f"bench_out.{fmt}"
        results[fmt] = {
            "ok": res.returncode == 0 and out_path.is_file(),
            "wall_ms": round(wall_ms, 2),
            "bytes": out_path.stat().st_size if out_path.is_file() else 0,
            "stderr": res.stderr.strip()[-200:] if res.returncode != 0 else "",
        }
    return results


def run_mdi_5_docs(
    engine: str,
    cpu_cap: float,
    mem_cap_mb: int,
    display_num: int,
    env: dict[str, str],
    io_dir: Path,
    stage_dir: Path | None,
    ld_name: str,
    font_dir: Path | None,
) -> dict[str, object]:
    cname = f"we_bench_mdi5_{engine}_{os.getpid()}"
    stop_container(cname)
    if engine == "wordexact":
        assert stage_dir is not None
        app_args = ["--canvas-size", "850x568", "--hide-cursor", *[f"/work/{p.name}" for p in MDI_FIXTURES]]
        cmd = wordexact_container_cmd(
            cname, cpu_cap, mem_cap_mb, display_num, io_dir, stage_dir, ld_name, font_dir, app_args, copy_in=MDI_FIXTURES
        )
        patterns = ["wordexact"]
    else:
        cmd = xwp_container_cmd(cname, cpu_cap, mem_cap_mb, display_num, io_dir, docs=MDI_FIXTURES)
        patterns = ["minimal_hello", "Document"]

    try:
        t0 = time.monotonic()
        subprocess.run(cmd, check=True, stdout=subprocess.DEVNULL)
        pid = docker_container_pid(cname, timeout=10.0)
        mon = ProcMonitor(pid) if pid > 0 else None
        if mon:
            mon.start()
        wid = wait_for_window(env, patterns, cname, timeout=45.0)
        if wid is None:
            return {"ok": False, "state": docker_container_state(cname), "peak_rss": mon.stop() if mon else {}}
        time.sleep(0.8)
        subprocess.run(["xdotool", "windowfocus", "--sync", wid], env=env, check=False, stderr=subprocess.DEVNULL)
        for _ in range(5):
            subprocess.run(["xdotool", "key", "ctrl+F6"], env=env, check=False)
            time.sleep(0.35)
        wall_ms = (time.monotonic() - t0) * 1000.0
        peak = mon.stop() if mon else {}
        return {
            "ok": True,
            "docs_count": len(MDI_FIXTURES),
            "wall_ms": round(wall_ms, 2),
            "peak_rss": peak,
            "state": docker_container_state(cname),
        }
    finally:
        stop_container(cname)


def med(trials: list[dict[str, object]], key: str) -> float | None:
    vals = [float(t[key]) for t in trials if t.get("ok") and isinstance(t.get(key), (int, float))]
    return round(statistics.median(vals), 2) if vals else None


def med_rss(trials: list[dict[str, object]], key: str) -> float | None:
    vals = [
        float(t["peak_rss"][key])
        for t in trials
        if t.get("ok") and isinstance(t.get("peak_rss"), dict) and isinstance(t["peak_rss"].get(key), (int, float))
    ]
    return round(statistics.median(vals), 1) if vals else None


def summarize_engine(cold_trials, doc_trials, mdi_result, extra_export=None) -> dict[str, object]:
    summary: dict[str, object] = {
        "cold_startup_wall_ms": med(cold_trials, "startup_wall_ms"),
        "cold_startup_cpu_ms": med(cold_trials, "startup_cpu_ms"),
        "cold_startup_vm_hwm_kb": med_rss(cold_trials, "vm_hwm_kb"),
        "cold_startup_rss_anon_kb": med_rss(cold_trials, "rss_anon_kb"),
        "cold_startup_rss_file_kb": med_rss(cold_trials, "rss_file_kb"),
        "open_multipage_wall_ms": med(doc_trials, "startup_wall_ms"),
        "open_multipage_cpu_ms": med(doc_trials, "startup_cpu_ms"),
        "typing_120_wall_ms": med(doc_trials, "typing_120_wall_ms"),
        "typing_120_cpu_ms": med(doc_trials, "typing_120_cpu_ms"),
        "scroll_wall_ms": med(doc_trials, "scroll_wall_ms"),
        "scroll_cpu_ms": med(doc_trials, "scroll_cpu_ms"),
        "reveal_toggle_wall_ms": med(doc_trials, "reveal_toggle_wall_ms"),
        "reveal_toggle_cpu_ms": med(doc_trials, "reveal_toggle_cpu_ms"),
        "save_wpd_wall_ms": med(doc_trials, "save_wpd_wall_ms"),
        "save_wpd_cpu_ms": med(doc_trials, "save_wpd_cpu_ms"),
        "interactive_vm_hwm_kb": med_rss(doc_trials, "vm_hwm_kb"),
        "interactive_rss_anon_kb": med_rss(doc_trials, "rss_anon_kb"),
        "interactive_rss_file_kb": med_rss(doc_trials, "rss_file_kb"),
        "mdi_5_docs": mdi_result,
        "raw_cold_trials": cold_trials,
        "raw_doc_trials": doc_trials,
    }
    if extra_export is not None:
        summary["export_ps_pdf"] = extra_export
    return summary


def fmt_mb(kb: float | int | None) -> str:
    if kb is None:
        return "n/a"
    return f"{kb / 1024.0:.2f} MiB ({int(kb)} KiB)"


def fmt_val(v: float | int | None, suffix: str = " ms") -> str:
    if v is None:
        return "n/a"
    return f"{v:.2f}{suffix}"


def write_summary_md(path: Path, data: dict[str, object]) -> None:
    we = data["engines"].get("wordexact", {})
    xwp = data["engines"].get("xwp")
    lines = [
        "# Phase 7 Constrained Head-to-Head Benchmark",
        "",
        f"- CPU cap: `{data['cpu_cap']}` cores (`debian:bookworm-slim` cgroup v2)",
        f"- Memory cap: `{data['mem_cap_mb']} MiB` (`--memory-swap={data['mem_cap_mb']}m`)",
        f"- Trials: `{data['trials']}` (reporting medians)",
        f"- Font dir: `{data['font_dir']}`",
        "",
        "| Metric | `wordexact` (release) | `xwp` 8.1 (i386) |",
        "| --- | ---: | ---: |",
    ]
    def row(label: str, key: str, fmt):
        wv = fmt(we.get(key))
        xv = fmt(xwp.get(key)) if xwp else "skipped"
        lines.append(f"| {label} | {wv} | {xv} |")

    row("Cold startup wall", "cold_startup_wall_ms", fmt_val)
    row("Cold startup CPU", "cold_startup_cpu_ms", fmt_val)
    row("Cold startup Peak RSS (`VmHWM`)", "cold_startup_vm_hwm_kb", fmt_mb)
    row("Cold startup `RssAnon`", "cold_startup_rss_anon_kb", fmt_mb)
    row("Cold startup `RssFile`", "cold_startup_rss_file_kb", fmt_mb)
    row("Open `phase5_multipage.wpd` wall", "open_multipage_wall_ms", fmt_val)
    row("Open `phase5_multipage.wpd` CPU", "open_multipage_cpu_ms", fmt_val)
    row("Type 120 chars wall", "typing_120_wall_ms", fmt_val)
    row("Type 120 chars CPU", "typing_120_cpu_ms", fmt_val)
    row("Scroll (`PgDn`x3/`PgUp`x3) wall", "scroll_wall_ms", fmt_val)
    row("Scroll (`PgDn`x3/`PgUp`x3) CPU", "scroll_cpu_ms", fmt_val)
    row("Reveal Codes toggle wall", "reveal_toggle_wall_ms", fmt_val)
    row("Reveal Codes toggle CPU", "reveal_toggle_cpu_ms", fmt_val)
    row("Save `.wpd` (`Ctrl+S`) wall", "save_wpd_wall_ms", fmt_val)
    row("Save `.wpd` (`Ctrl+S`) CPU", "save_wpd_cpu_ms", fmt_val)
    row("Interactive Peak RSS (`VmHWM`)", "interactive_vm_hwm_kb", fmt_mb)
    row("Interactive `RssAnon`", "interactive_rss_anon_kb", fmt_mb)
    row("Interactive `RssFile`", "interactive_rss_file_kb", fmt_mb)

    we_mdi = (we.get("mdi_5_docs") or {}).get("peak_rss", {}).get("vm_hwm_kb")
    xwp_mdi = (xwp.get("mdi_5_docs") or {}).get("peak_rss", {}).get("vm_hwm_kb") if xwp else None
    lines.append(f"| 5-doc MDI Peak RSS (`VmHWM`) | {fmt_mb(we_mdi)} | {fmt_mb(xwp_mdi) if xwp else 'skipped'} |")

    exp = we.get("export_ps_pdf") or {}
    if exp:
        pdf_e = exp.get("pdf", {})
        ps_e = exp.get("ps", {})
        lines.append(
            f"| PDF export (`wp-cli`) | {pdf_e.get('wall_ms', 'n/a')} ms ({pdf_e.get('bytes', 0)} B) | N/A (`xwppmgr` SIGSEGV headless) |"
        )
        lines.append(
            f"| PS export (`wp-cli`) | {ps_e.get('wall_ms', 'n/a')} ms ({ps_e.get('bytes', 0)} B) | N/A (`xwppmgr` SIGSEGV headless) |"
        )

    lines.append("")
    path.write_text("\n".join(lines))


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--wordexact-only", action="store_true")
    parser.add_argument("--cpu-cap", type=float, default=0.10)
    parser.add_argument("--mem-cap-mb", type=int, default=24)
    parser.add_argument("--trials", type=int, default=3)
    parser.add_argument("--out-dir", type=Path, default=REPO_ROOT / "reference" / "phase7_bench")
    parser.add_argument("--wp-gui", type=Path, default=REPO_ROOT / "target" / "release" / "wp-gui")
    parser.add_argument("--wp-cli", type=Path, default=REPO_ROOT / "target" / "release" / "wp-cli")
    parser.add_argument("--display", type=int, default=92)
    args = parser.parse_args()

    wp_gui = args.wp_gui.resolve()
    wp_cli = args.wp_cli.resolve() if args.wp_cli.is_file() else None
    if not wp_gui.is_file():
        print(f"Error: wp-gui binary not found at {wp_gui}", file=sys.stderr)
        return 1
    if not args.wordexact_only and not (SYSROOT / "usr" / "lib" / "wp8" / "wpbin" / "xwp").is_file():
        print("Error: reference/sysroot xwp not found. Run setup_reference.sh and run_wp81_xvfb.sh --setup-only first.", file=sys.stderr)
        return 1

    out_dir = args.out_dir.resolve()
    out_dir.mkdir(parents=True, exist_ok=True)
    io_dir = out_dir / "work_io"
    io_dir.mkdir(parents=True, exist_ok=True)
    for f in MDI_FIXTURES:
        shutil.copy2(f, io_dir / f.name)

    stage_dir = out_dir / "stage_we"
    ld_name, copied_libs = stage_wordexact(stage_dir, wp_gui, wp_cli)
    font_dir = find_corel_font_dir()
    print(f"Staged wp-gui + {len(copied_libs)} libs (loader={ld_name}), font_dir={font_dir}")

    fp_parts = [
        "/usr/share/fonts/X11/misc",
        "/usr/share/fonts/X11/75dpi",
        "/usr/share/fonts/X11/100dpi",
        "/usr/share/fonts/X11/Type1",
    ]
    if (SYSROOT / "usr" / "lib" / "wp8" / "shlib10" / "fonts").is_dir():
        fp_parts.append(str(SYSROOT / "usr" / "lib" / "wp8" / "shlib10" / "fonts"))
    if (SYSROOT / "usr" / "X11R6" / "lib" / "X11" / "fonts" / "Type1").is_dir():
        fp_parts.append(str(SYSROOT / "usr" / "X11R6" / "lib" / "X11" / "fonts" / "Type1"))

    xvfb_log = open(out_dir / "xvfb.log", "w")
    xvfb = subprocess.Popen(
        ["Xvfb", f":{args.display}", "-screen", "0", "1024x768x24", "-ac", "-fp", ",".join(fp_parts)],
        stdout=xvfb_log,
        stderr=subprocess.STDOUT,
    )
    env = dict(os.environ, DISPLAY=f":{args.display}")

    try:
        time.sleep(0.9)
        results: dict[str, object] = {
            "cpu_cap": args.cpu_cap,
            "mem_cap_mb": args.mem_cap_mb,
            "trials": args.trials,
            "font_dir": str(font_dir) if font_dir else None,
            "wp_gui_bytes": wp_gui.stat().st_size,
            "wp_cli_bytes": wp_cli.stat().st_size if wp_cli else None,
            "staged_lib_count": len(copied_libs),
            "engines": {},
        }

        engines = ["wordexact"] if args.wordexact_only else ["wordexact", "xwp"]
        for engine in engines:
            print(f"\n=== Benchmarking {engine} (cpus={args.cpu_cap}, mem={args.mem_cap_mb}m, trials={args.trials}) ===")
            cold_trials = []
            doc_trials = []
            for t in range(args.trials):
                c_res = run_interactive_trial(
                    engine, t, args.cpu_cap, args.mem_cap_mb, args.display, env, io_dir, stage_dir, ld_name, font_dir, with_doc=False
                )
                print(f"  [{engine} cold #{t+1}] ok={c_res['ok']} wall={c_res.get('startup_wall_ms')}ms cpu={c_res.get('startup_cpu_ms')}ms hwm={c_res.get('peak_rss', {}).get('vm_hwm_kb')}kB")
                cold_trials.append(c_res)
                d_res = run_interactive_trial(
                    engine, t, args.cpu_cap, args.mem_cap_mb, args.display, env, io_dir, stage_dir, ld_name, font_dir, with_doc=True
                )
                print(f"  [{engine} doc  #{t+1}] ok={d_res['ok']} open={d_res.get('startup_wall_ms')}ms type120={d_res.get('typing_120_cpu_ms')}cpu_ms hwm={d_res.get('peak_rss', {}).get('vm_hwm_kb')}kB")
                doc_trials.append(d_res)

            mdi_res = run_mdi_5_docs(
                engine, args.cpu_cap, args.mem_cap_mb, args.display, env, io_dir, stage_dir, ld_name, font_dir
            )
            print(f"  [{engine} mdi5] ok={mdi_res['ok']} hwm={mdi_res.get('peak_rss', {}).get('vm_hwm_kb')}kB")

            extra_export = None
            if engine == "wordexact" and wp_cli is not None:
                extra_export = run_wordexact_cli_export(
                    args.cpu_cap, args.mem_cap_mb, args.display, io_dir, stage_dir, ld_name, font_dir
                )
                print(f"  [wordexact export] pdf={extra_export['pdf']} ps={extra_export['ps']}")

            results["engines"][engine] = summarize_engine(cold_trials, doc_trials, mdi_res, extra_export=extra_export)

        json_path = out_dir / "results.json"
        md_path = out_dir / "summary.md"
        json_path.write_text(json.dumps(results, indent=2))
        write_summary_md(md_path, results)
        print(f"\nWrote {json_path} and {md_path}")
        return 0
    finally:
        xvfb.terminate()
        xvfb.wait(timeout=5.0)
        xvfb_log.close()
        shutil.rmtree(stage_dir, ignore_errors=True)
        shutil.rmtree(io_dir, ignore_errors=True)


if __name__ == "__main__":
    raise SystemExit(main())
