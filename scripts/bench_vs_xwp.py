#!/usr/bin/env python3
"""Interactive speed and memory of wp-gui against WordPerfect 8.1 (xwp), measured fairly.

What is timed
  Each step is sent with xdotool and timed until the *work* is finished: the end of the last CPU
  burst of the program or of the X server, not a fixed sleep. A step ends when both have been quiet
  for --quiet seconds. That silence is not counted. If a step hits --limit it is reported as
  unfinished, never as a time.

What is counted
  Program CPU comes from the container's cgroup (all processes, nanoseconds). X server CPU comes
  from /proc/<pid>/schedstat and is reported on its own and in the total, because a program can move
  its work into the server. The program's idle rate (caret blink) is measured and subtracted, and
  a burst no larger than the largest one seen while idling does not prolong a step. Work that a
  program puts off until it has been idle is waited for before the steps it could fall into, and
  reported as "background".

What is checked
  After typing and saving, the saved file is read back and must hold the text typed: exactly the
  paragraphs of the input plus the typed text once. A fast wrong answer fails.

Documents: plain text of 2, 40 and 200 pages, and "rich", about 20 pages with tables, footnotes,
bold, italic and font changes. Both programs start with Reveal Codes off
and check spelling while typing, as WP does unless told otherwise.

Limits: both programs run in the same image with the same --cpus, --memory and no swap. Xvfb is
outside the limit, one fresh server per trial.

Everything written stays in the gitignored reference/bench_vs_xwp/ unless --out says otherwise.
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
import time
from pathlib import Path

IMAGE = "debian:bookworm-slim"
SENTENCE = (
    "The quick brown fox jumps over the lazy dog while the committee reviews the annual report "
    "and considers several amendments to the bylaws. "
)
TYPED = (
    "The quick brown fox jumps over the lazy dog while benchmarking WordPerfect 8.1 "
    "against wordexact under 486-class limits."
)
# pages -> paragraphs of four sentences and a blank line (US Letter, 1" margins, 12 pt)
PARAGRAPHS = {"2": 8, "40": 240, "200": 1170, "rich": 90}
# Steps whose totals are compared by --gate.
GATED = ["open", "type_600", "key_ms", "end_after_edit", "pgdn_10", "pgup_10", "reveal_on", "reveal_off",
         "ctrl_end", "ctrl_home", "down_60", "scroll_20", "save"]
# The down arrow of the vertical scroll bar, from the corner of the window as it opens on the
# 1024x768 screen used here. Found on screenshots; a click scrolls 20 px in WP and 24 in wp-gui.
SCROLL_ARROW = {"xwp": ("872", "623"), "wordexact": ("861", "616")}


# --- inputs ---------------------------------------------------------------------------------

def rich_paragraph(i: int) -> list[dict]:
    def typed(text: str) -> dict:
        return {"cmd": "type_text", "text": text}

    cmds = [typed(f"Paragraph {i + 1}. ")]
    for attr in ("Bold", "Italic", "Underline"):
        cmds += [{"cmd": "toggle_attr", "attr": attr}, typed("The committee "), {"cmd": "toggle_attr", "attr": attr},
                 typed(SENTENCE)]
    if i % 3 == 0:
        cmds.append({"cmd": "insert_footnote", "text": f"See the minutes of meeting {i + 1}."})
    cmds.append(typed(SENTENCE + "\n\n"))
    if i % 5 == 2:
        cells = ["Item", "Amount", "Year"]
        for r in range(8):
            cells += [f"Amendment {r}", str(r * 17), str(1990 + r)]
        cmds += [{"cmd": "insert_table", "rows": 9, "cols": 3, "cells": cells}, typed("\n")]
    return cmds


def make_document(cli: Path, pages: str, out: Path) -> None:
    n = PARAGRAPHS[pages]
    if pages == "rich":
        body = [c for i in range(n) for c in rich_paragraph(i)]
    else:
        body = [{"cmd": "type_text", "text": "".join(f"Paragraph {i + 1}. {SENTENCE * 4}\n\n" for i in range(n))}]
    cmds = [{"cmd": "new_doc"}, *body, {"cmd": "save_wpd", "path": str(out)}]
    subprocess.run([cli, "json"], input="\n".join(map(json.dumps, cmds)) + "\n", text=True,
                   check=True, stdout=subprocess.DEVNULL)


def text_of(cli: Path, wpd: Path) -> str:
    out = wpd.with_suffix(".txt")
    out.unlink(missing_ok=True)
    subprocess.run([cli, "convert", "--in", str(wpd), "--out", str(out)], check=True, capture_output=True)
    return re.sub(r"\s+", " ", out.read_text(encoding="utf-8", errors="replace"))


def check_saved(cli: Path, before: Path, after: Path, typed: str) -> str:
    """'ok', or what is wrong with the saved file."""
    old, new = text_of(cli, before), text_of(cli, after)
    # QuickCorrect may capitalise the first letter after a full stop.
    old, new, typed = old.lower(), new.lower(), re.sub(r"\s+", " ", typed).lower()
    if new.count(typed) != 1:
        return f"typed text found {new.count(typed)} times"
    # The converter prints the note numbers that WP stores, so digits of a document with notes are
    # not compared.
    skip = r"[\s\d]" if "rich" in before.name else r"\s"
    if re.sub(skip, "", new.replace(typed, "", 1)) != re.sub(skip, "", old):
        return "other text changed"
    return "ok"


# --- measuring ------------------------------------------------------------------------------

class Cgroup:
    """CPU and memory counters of one container, cgroup v1 or v2."""

    def __init__(self, cid: str):
        v1 = Path("/sys/fs/cgroup/cpuacct/docker") / cid
        if v1.is_dir():
            self.cpu, self.div = v1 / "cpuacct.usage", 1e6
            self.peak = Path("/sys/fs/cgroup/memory/docker") / cid / "memory.max_usage_in_bytes"
        else:
            v2 = next((p for p in (Path("/sys/fs/cgroup/system.slice") / f"docker-{cid}.scope",
                                   Path("/sys/fs/cgroup/docker") / cid) if p.is_dir()), None)
            if v2 is None:
                raise RuntimeError("container cgroup not found")
            self.cpu, self.div, self.peak = v2 / "cpu.stat", 1e3, v2 / "memory.peak"

    def cpu_ms(self) -> float:
        first = self.cpu.read_text().split()
        return int(first[0] if len(first) == 1 else first[1]) / self.div

    def peak_mib(self) -> float | None:
        try:
            return round(int(self.peak.read_text()) / 2**20, 1)
        except OSError:
            return None


def sched_ms(pid: int) -> float:
    total = 0
    for t in Path(f"/proc/{pid}/task").iterdir():
        try:
            total += int((t / "schedstat").read_text().split()[0])
        except OSError:
            pass
    return total / 1e6


def status_mib(pid: int, key: str) -> float | None:
    try:
        for line in Path(f"/proc/{pid}/status").read_text().splitlines():
            if line.startswith(key + ":"):
                return round(int(line.split()[1]) / 1024, 2)
    except OSError:
        pass
    return None


class Probe:
    def __init__(self, cg: Cgroup, xpid: int, quiet: float, limit: float):
        self.cg, self.xpid, self.quiet, self.limit = cg, xpid, quiet, limit
        self.idle_app = self.idle_x = 0.0  # ms per second
        # CPU within one 10 ms look that counts as work. A caret blink must stay below it.
        self.burst_app = self.burst_x = 0.7

    def measure_idle(self, seconds: float = 3.0) -> None:
        """Rate and largest burst of an idle program: several blinks of the caret."""
        a0, x0, t = self.cg.cpu_ms(), sched_ms(self.xpid), time.monotonic()
        a, x, top_a, top_x = a0, x0, 0.0, 0.0
        while time.monotonic() - t < seconds:
            time.sleep(0.01)
            na, nx = self.cg.cpu_ms(), sched_ms(self.xpid)
            top_a, top_x = max(top_a, na - a), max(top_x, nx - x)
            a, x = na, nx
        dt = time.monotonic() - t
        self.idle_app = (a - a0) / dt
        self.idle_x = (x - x0) / dt
        # Half as much again as the largest blink, but never so high that real work is missed.
        self.burst_app = min(max(0.7, 1.5 * top_a), 3.0)
        self.burst_x = min(max(0.7, 1.5 * top_x), 3.0)

    def step(self, action, quiet: float | None = None) -> dict:
        """Run `action`; wall ms to the end of the last CPU burst, and CPU ms spent, net of idle."""
        quiet = quiet or self.quiet
        a0, x0, t0 = self.cg.cpu_ms(), sched_ms(self.xpid), time.monotonic()
        action()
        sent = time.monotonic()
        a = x = end_a = end_x = None
        last = t0
        done = False
        a, x = self.cg.cpu_ms(), sched_ms(self.xpid)
        if a - a0 > 0.5 or x - x0 > 0.5:
            last = sent
        end_a, end_x = a, x
        while time.monotonic() - t0 < self.limit:
            time.sleep(0.01)
            na, nx, now = self.cg.cpu_ms(), sched_ms(self.xpid), time.monotonic()
            # A caret blink costs less than this in 10 ms; real work does not.
            if na - a > self.burst_app or nx - x > self.burst_x:
                last, end_a, end_x = now, na, nx
            a, x = na, nx
            if now - max(last, sent) > quiet:
                done = True
                break
        dt = last - t0
        r = {"wall": round(dt * 1000, 1), "app": round(max(0.0, end_a - a0 - self.idle_app * dt), 2),
             "x": round(max(0.0, end_x - x0 - self.idle_x * dt), 2)}
        r["cpu"] = round(r["app"] + r["x"], 2)
        if not done:
            r["unfinished"] = True
        return r


# --- containers -----------------------------------------------------------------------------

def stage(gui: Path, dst: Path) -> str:
    """Copy wp-gui, its libraries and the loader; return the loader's name."""
    shutil.rmtree(dst, ignore_errors=True)
    dst.mkdir(parents=True)
    subprocess.run(["strip", "-o", str(dst / "wp-gui"), str(gui)], check=True)
    loader = ""
    for m in re.finditer(r"(?:=> )?(/\S+) \(0x", subprocess.check_output(["ldd", str(gui)], text=True)):
        p = Path(m.group(1))
        shutil.copy2(p, dst / p.name)
        if p.name.startswith("ld-linux"):
            loader = p.name
    return loader


def docker_args(name: str, a, disp: int, io: Path) -> list[str]:
    return ["docker", "run", "-d", "--name", name, "--user", f"{os.getuid()}:{os.getgid()}",
            f"--cpus={a.cpu}", f"--memory={a.mem}m", f"--memory-swap={a.mem}m",
            "-v", "/tmp/.X11-unix:/tmp/.X11-unix", "-v", f"{io}:/work",
            "--tmpfs", "/home/wp:rw,mode=1777", "-e", f"DISPLAY=:{disp}", "-e", "HOME=/home/wp",
            "-e", "LANG=C", "-e", "LC_ALL=C", "-w", "/work"]


def command(engine: str, name: str, a, disp: int, io: Path, stg: Path, loader: str, doc: str) -> list[str]:
    root = a.repo / "reference/sysroot"
    cmd = docker_args(name, a, disp, io)
    if engine == "xwp":
        return cmd + [
            "-v", f"{root}/lib/ld-linux.so.1.9.11:/lib/ld-linux.so.1:ro",
            "-v", f"{root}/usr/lib/wp8:/usr/lib/wp8:ro",
            "-v", f"{root}/usr/lib/libc5-compat:/usr/lib/libc5-compat:ro",
            "-v", f"{root}/usr/X11R6:/usr/X11R6:ro",
            "-e", "PATH=/usr/lib/wp8/wpbin:/usr/lib/wp8/shbin10:/usr/bin:/bin",
            "-e", "LD_LIBRARY_PATH=/usr/lib/wp8/wpbin:/usr/lib/wp8/shlib10:/usr/lib/libc5-compat:/lib:/usr/lib",
            IMAGE, "/usr/lib/wp8/wpbin/xwp", "-display", f":{disp}", f"/work/{doc}"]
    fonts = root / "usr/X11R6/lib/X11/fonts/Type1"
    for p in ("/etc/fonts", "/usr/share/fonts", "/var/cache/fontconfig"):
        if Path(p).exists():
            cmd += ["-v", f"{p}:{p}:ro"]
    return cmd + ["-v", f"{stg}:/opt/we:ro", "-v", f"{fonts}:/opt/fonts:ro", IMAGE,
                  f"/opt/we/{loader}", "--library-path", "/opt/we", "/opt/we/wp-gui",
                  "--font-dir", "/opt/fonts", "--no-reveal-codes", "--spell-as-you-go",
                  *a.gui_arg, f"/work/{doc}"]


def inspect(name: str, fmt: str) -> str:
    return subprocess.run(["docker", "inspect", "-f", fmt, name], capture_output=True, text=True).stdout.strip()


def xdo(env: dict, *args: str) -> str:
    return subprocess.run(["xdotool", *args], env=env, capture_output=True, text=True).stdout


def find_window(env: dict, names: list[str], cname: str, timeout: float) -> str | None:
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        for n in names:
            for wid in reversed(xdo(env, "search", "--onlyvisible", "--name", n).split()):
                m = re.search(r"WIDTH=(\d+)", xdo(env, "getwindowgeometry", "--shell", wid))
                if m and int(m.group(1)) >= 600:
                    return wid
        if inspect(cname, "{{.State.Running}}") != "true":
            return None
        time.sleep(0.05)
    return None


def trial(engine: str, i: int, pages: str, src: Path, a, stg: Path, loader: str) -> dict:
    disp = a.display
    env = dict(os.environ, DISPLAY=f":{disp}")
    s = a.repo / "reference/sysroot"
    fp = ",".join(p for p in ("/usr/share/fonts/X11/misc", "/usr/share/fonts/X11/75dpi",
                              "/usr/share/fonts/X11/100dpi", "/usr/share/fonts/X11/Type1",
                              f"{s}/usr/lib/wp8/shlib10/fonts", f"{s}/usr/X11R6/lib/X11/fonts/Type1")
                  if Path(p).is_dir())
    io = a.out / f"io_{disp}"
    shutil.rmtree(io, ignore_errors=True)
    io.mkdir(parents=True)
    os.chmod(io, 0o777)
    shutil.copy2(src, io / src.name)
    X = subprocess.Popen(["Xvfb", f":{disp}", "-screen", "0", "1024x768x24", "-ac", "-fp", fp],
                         stderr=subprocess.DEVNULL)
    name = f"bench_{a.tag}{engine}_{disp}_{os.getpid()}_{i}"
    r: dict = {"engine": engine, "pages": pages, "trial": i}
    try:
        time.sleep(0.7)
        # On a busy machine the server can take longer to listen; a program started before that
        # ends at once with "can't open display", which looks like a program that shows no window.
        ready = time.monotonic() + 10
        while not Path(f"/tmp/.X11-unix/X{disp}").exists() and X.poll() is None and time.monotonic() < ready:
            time.sleep(0.05)
        if X.poll() is not None:
            raise RuntimeError(f"Xvfb :{disp} did not start (display in use?)")
        x0, t0 = sched_ms(X.pid), time.monotonic()
        res = subprocess.run(command(engine, name, a, disp, io, stg, loader, src.name),
                             capture_output=True, text=True, check=True)
        cg = Cgroup(res.stdout.strip())
        pid = int(inspect(name, "{{.State.Pid}}") or 0)
        names = ["wordexact"] if engine == "wordexact" else [src.stem, "Document"]
        win = find_window(env, names, name, a.limit)
        if not win:
            r["failed"] = "no window"
            return r
        p = Probe(cg, X.pid, a.quiet, a.limit)
        p.step(lambda: None, quiet=1.2)
        # Opening: from `docker run` to the end of the last burst, CPU since the start.
        op = p.step(lambda: None, quiet=0.3)
        r["open"] = {"wall": round((time.monotonic() - t0) * 1000 - 1500 - op["wall"], 1),
                     "app": round(cg.cpu_ms(), 1), "x": round(sched_ms(X.pid) - x0, 1)}
        r["open"]["cpu"] = round(r["open"]["app"] + r["open"]["x"], 1)
        r["rss_open_mib"] = status_mib(pid, "VmHWM")
        xdo(env, "windowraise", win)
        xdo(env, "windowfocus", "--sync", win)
        x, y = ("108", "260") if engine == "xwp" else ("300", "260")
        xdo(env, "mousemove", "--window", win, x, y, "click", "1")
        # Let work put off at opening finish first: it is reported, and must not count as idling.
        r["background_open"] = p.step(lambda: None, quiet=3.5)
        p.measure_idle()
        r["idle_ms_per_s"] = {"app": round(p.idle_app, 2), "x": round(p.idle_x, 2)}
        r["burst_ms"] = {"app": round(p.burst_app, 2), "x": round(p.burst_x, 2)}
        typed = (TYPED + " ") * 5
        key = lambda k: (lambda: xdo(env, "key", "--clearmodifiers", k))
        r["type_600"] = p.step(lambda: xdo(env, "type", "--delay", "0", "--clearmodifiers", typed))
        if a.shots:
            subprocess.run(["import", "-window", "root", str(a.out / f"{engine}_{pages}_typed.png")], env=env)
        # One key at a time, as a person types: latency, not batching.
        singles = [p.step(key(c), quiet=0.25) for c in "abcdefg"]
        r["key_ms"] = {k: round(statistics.median(q[k] for q in singles), 2) for k in ("wall", "app", "x", "cpu")}
        # The end of the document right after an edit at its start: no time to work ahead.
        r["end_after_edit"] = p.step(lambda: xdo(env, "key", "--clearmodifiers", "h", "ctrl+End"))
        key("ctrl+Home")()
        # Work left for idle time. Reported, not gated: nobody waits for it, but it is not free.
        r["background"] = p.step(lambda: None, quiet=3.5)
        r["pgdn_10"] = p.step(lambda: [key("Page_Down")() for _ in range(10)])
        r["pgup_10"] = p.step(lambda: [key("Page_Up")() for _ in range(10)])
        r["reveal_on"] = p.step(key("alt+F3"))
        r["reveal_off"] = p.step(key("alt+F3"))
        r["ctrl_end"] = p.step(key("ctrl+End"))
        r["ctrl_home"] = p.step(key("ctrl+Home"))
        # A held key: 60 Down arrows at 30 a second. The wall time is mostly the 2 s of sending.
        held = ["key", "--clearmodifiers", "--delay", "33", "--repeat", "60", "Down"]
        r["down_60"] = p.step(lambda: xdo(env, *held))
        p.step(key("ctrl+Home"))
        # 20 clicks on the down arrow of the scroll bar, 30 a second.
        arrow = ["mousemove", "--window", win, *SCROLL_ARROW[engine], "click", "--repeat", "20", "--delay", "33", "1"]
        r["scroll_20"] = p.step(lambda: xdo(env, *arrow))
        xdo(env, "mousemove", "--window", win, x, y)
        # A program may start work it has put off once it has been idle for a while. Let that
        # happen now, so that it is not taken for a part of saving.
        r["background_before_save"] = p.step(lambda: None, quiet=2.6)
        saved = io / src.name
        before = saved.stat().st_mtime_ns
        r["save"] = p.step(key("ctrl+s"), quiet=1.0)
        r["rss_peak_mib"] = status_mib(pid, "VmHWM")
        r["cgroup_peak_mib"] = cg.peak_mib()
        if saved.stat().st_mtime_ns == before:
            r["text"] = "file not saved"
        else:
            r["text"] = check_saved(a.cli, src, saved, typed + "abcdefgh")
        return r
    except (OSError, ValueError, subprocess.CalledProcessError) as e:
        r["failed"] = f"{type(e).__name__}: {e}"
        return r
    finally:
        r["oom_killed"] = inspect(name, "{{.State.OOMKilled}}") == "true"
        r["alive"] = inspect(name, "{{.State.Running}}") == "true"
        subprocess.run(["docker", "rm", "-f", name], capture_output=True)
        X.terminate()
        X.wait()


# --- report ---------------------------------------------------------------------------------

def median_of(rows: list[dict], step: str, field: str) -> float | None:
    v = [r[step][field] for r in rows if step in r and not r[step].get("unfinished")]
    return round(statistics.median(v), 1) if v and len(v) == len(rows) else None


def allowed(step: str, xwp_ms: float, a) -> float:
    """How many ms slower than WP a step may be: a share of WP's time, but at least what runs differ by."""
    return max(xwp_ms * a.tolerance, a.key_slack_ms if step == "key_ms" else a.slack_ms)


def report(rows: list[dict], a) -> tuple[str, list[str]]:
    out, bad = [], []
    for pages in a.pages:
        sel = {e: [r for r in rows if r["engine"] == e and r["pages"] == pages] for e in a.engines}
        out.append(f"\n{pages if pages == 'rich' else pages + ' pages'}, {a.cpu} CPU, {a.mem} MiB, median of {a.trials}")
        out.append(f"{'':12}" + "".join(f"{e + ' wall':>17}{'cpu app+x':>18}" for e in a.engines))
        for step in GATED:
            line, wall, cpu = f"{step:12}", {}, {}
            for e in a.engines:
                wall[e], cpu[e] = median_of(sel[e], step, "wall"), median_of(sel[e], step, "cpu")
                line += f"{str(wall[e]):>17}{str(median_of(sel[e], step, 'app')) + '+' + str(median_of(sel[e], step, 'x')):>18}"
            out.append(line)
            if {"wordexact", "xwp"} <= set(a.engines):
                for what, v in (("wall", wall), ("cpu", cpu)):
                    if v["wordexact"] is None:
                        bad.append(f"{pages}p {step}: wordexact did not finish")
                        break
                    if v["xwp"] is not None and v["wordexact"] > v["xwp"] + allowed(step, v["xwp"], a):
                        bad.append(f"{pages}p {step} {what}: {v['wordexact']} ms against {v['xwp']} ms")
        for what, step in (("after opening", "background_open"), ("after the edits", "background"),
                           ("before saving", "background_before_save")):
            out.append(f"  work left for idle time {what}, cpu ms: " + ", ".join(f"{e} {median_of(sel[e], step, 'cpu')}" for e in a.engines))
        for e in a.engines:
            for r in sel[e]:
                out.append(f"  {e} #{r['trial']}: peak {r.get('rss_peak_mib')} MiB, cgroup {r.get('cgroup_peak_mib')} MiB, "
                           f"idle {r.get('idle_ms_per_s')}, burst {r.get('burst_ms')}, text {r.get('text')}, oom {r['oom_killed']}"
                           + (f", FAILED {r['failed']}" if "failed" in r else ""))
                if e == "wordexact" and (r.get("text") != "ok" or r["oom_killed"] or not r["alive"]):
                    bad.append(f"{pages}p trial {r['trial']}: text {r.get('text')}, oom {r['oom_killed']}, {r.get('failed', '')}")
    return "\n".join(out), bad


def main() -> int:
    repo = Path(os.environ.get("WORDEXACT_REPO", Path(__file__).resolve().parent.parent))
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--repo", type=Path, default=repo)
    ap.add_argument("--gui", type=Path, help="wp-gui to measure (default target-nopango/release/wp-gui)")
    ap.add_argument("--cli", type=Path, help="wp-cli used to make and read the documents")
    ap.add_argument("--engines", type=lambda s: s.split(","), default=["wordexact", "xwp"])
    ap.add_argument("--pages", type=lambda s: s.split(","), default=list(PARAGRAPHS))
    ap.add_argument("--cpu", type=float, default=0.10)
    ap.add_argument("--mem", type=int, default=24, help="MiB, no swap")
    ap.add_argument("--trials", type=int, default=3)
    ap.add_argument("--display", type=int, default=162)
    ap.add_argument("--quiet", type=float, default=0.6)
    ap.add_argument("--limit", type=float, default=60.0)
    ap.add_argument("--gui-arg", action="append", default=[])
    ap.add_argument("--tag", default="", help="put into the names of the containers, to tell them from those of other runs")
    ap.add_argument("--shots", action="store_true")
    ap.add_argument("--out", type=Path)
    ap.add_argument("--gate", action="store_true", help="exit 1 if wordexact is slower, is killed or loses text")
    ap.add_argument("--tolerance", type=float, default=0.10)
    ap.add_argument("--slack-ms", type=float, default=100.0,
                    help="ms a step may always be slower; runs at 0.10 CPU differ by about 100")
    ap.add_argument("--key-slack-ms", type=float, default=5.0, help="the same for one typed character")
    a = ap.parse_args()
    a.repo = a.repo.resolve()
    a.gui = (a.gui or a.repo / "target-nopango/release/wp-gui").resolve()
    a.cli = (a.cli or a.repo / "target/release/wp-cli").resolve()
    a.out = (a.out or a.repo / "reference/bench_vs_xwp").resolve()
    a.out.mkdir(parents=True, exist_ok=True)
    stg = a.out / f"stage_{a.display}"
    loader = stage(a.gui, stg) if "wordexact" in a.engines else ""
    rows = []
    for pages in a.pages:
        src = a.out / f"bench{pages}p.wpd"
        if not src.exists():
            make_document(a.cli, pages, src)
        for i in range(a.trials):
            for e in a.engines:  # alternate, so load on the machine hits both
                rows.append(trial(e, i, pages, src, a, stg, loader))
                print(json.dumps(rows[-1]), flush=True)
    text, bad = report(rows, a)
    print(text)
    (a.out / "results.json").write_text(json.dumps({"cpu": a.cpu, "mem": a.mem, "rows": rows}, indent=1))
    for b in bad:
        print("WORSE:", b)
    return 1 if a.gate and bad else 0


if __name__ == "__main__":
    sys.exit(main())
