#!/usr/bin/env python3
"""Benchmark runner: rust-ui vs. Tauri 2 + React.

Builds both sides in release mode, runs each measurement mode N times,
alternating between the two apps, samples the involved processes externally
(RSS and CPU time via ps) and prints Markdown tables with median/min/max per
metric. Standard library only.

Mode mapping:
- Legacy modes (startup, scroll, idle) run against bench/perf on the rust-ui
  side and the original measurement UI on the Tauri side.
- Shell modes (switch, mount-unmount, typing, filter, animation, memory) run
  against bench/bench-rui on the rust-ui side and the app shell on the Tauri
  side. Both shell UIs mirror each other (see docs/content/5.reference/benchmark-tauri-react.md).
- resize is skipped on both sides: the rust-ui platform exposes no
  programmatic window resize, so no equivalent measurement is possible.

Process attribution on macOS: the Tauri side renders through WKWebView, whose
WebContent/GPU/Networking XPC processes are reparented to launchd (PPID 1), so
a ppid chain does not find them. They are attributed by name instead: every
process whose command matches ``com.apple.WebKit.*`` that appears after the
app launch and was not in the pre-launch snapshot counts toward the Tauri
totals, plus the app process itself and its ppid descendants. Caveat: a
WebKit process spawned by an unrelated app during a measurement window would
be miscounted; on a quiet machine this does not happen (see
docs/content/5.reference/benchmark-tauri-react.md).

Memory mode prints marker lines ({"mode":"memory","mark":...}) at phase
boundaries; the runner timestamps every stdout line and attributes the
sampled RSS at each marker (median of the samples in the second before the
marker).

Usage: python3 bench/run.py [--skip-build] [--startup-runs 10] ...
"""

from __future__ import annotations

import argparse
import json
import os
import platform
import re
import statistics
import subprocess
import sys
import threading
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PERF_BIN = ROOT / "target" / "release" / "perf"
BENCH_RUI_BIN = ROOT / "target" / "release" / "bench-rui"
TAURI_DIR = ROOT / "bench" / "tauri-react"
TAURI_SRC_TAURI = TAURI_DIR / "src-tauri"
TAURI_BIN = TAURI_SRC_TAURI / "target" / "release" / "tauri-react-perf"

APP_NAMES = ["rust-ui", "tauri-react"]

WEBKIT_MARKER = "com.apple.WebKit."

# Dotted JSON paths are walked per metric row; "@" rows come from the
# external measurement instead of the app JSON:
#   @peak_rss_mb, @cpu_total_ms, @cpu_idle_ms, @rss:<mark>
STAT_KEYS = ["mean", "p50", "p95", "p99", "max"]


def stat_rows(prefix: str, path: str, unit: str = "ms") -> list[tuple[str, str]]:
    return [(f"{prefix} {key} ({unit})", f"{path}.{key}") for key in STAT_KEYS]


def legacy_rows(mode: str) -> list[tuple[str, str]]:
    if mode == "startup":
        return [
            ("startup_ms", "startup_ms"),
            ("first_frame_work_ms", "first_frame_work_ms"),
            ("Peak RSS (MiB)", "@peak_rss_mb"),
            ("CPU time total (ms)", "@cpu_total_ms"),
        ]
    if mode == "scroll":
        rows = [(f"interval {key} (ms)", f"interval_ms.{key}") for key in ["mean", "p95", "p99", "max"]]
        rows += [(f"work {key} (ms)", f"work_ms.{key}") for key in ["mean", "p95", "p99", "max"]]
        rows += [
            ("wakeups", "wakeups"),
            ("Peak RSS (MiB)", "@peak_rss_mb"),
            ("CPU time total (ms)", "@cpu_total_ms"),
        ]
        return rows
    # idle
    return [
        ("frames_during_idle", "frames_during_idle"),
        ("frames_total", "frames_total"),
        ("wakeups_total", "wakeups_total"),
        ("CPU time in the idle window (ms)", "@cpu_idle_ms"),
        ("Peak RSS (MiB)", "@peak_rss_mb"),
        ("CPU time total (ms)", "@cpu_total_ms"),
    ]


def shell_rows(mode: str) -> list[tuple[str, str]]:
    if mode == "switch":
        rows = stat_rows("overall", "overall_ms")
        for screen in ["list", "form", "dashboard", "detail"]:
            rows.append((f"{screen} mean (ms)", f"per_screen_ms.{screen}.mean"))
            rows.append((f"{screen} p95 (ms)", f"per_screen_ms.{screen}.p95"))
        rows.append(("Peak RSS (MiB)", "@peak_rss_mb"))
        return rows
    if mode == "mount-unmount":
        return (
            stat_rows("open", "open_ms")
            + stat_rows("close", "close_ms")
            + [("Peak RSS (MiB)", "@peak_rss_mb")]
        )
    if mode == "typing":
        return stat_rows("latency", "latency_ms") + [("Peak RSS (MiB)", "@peak_rss_mb")]
    if mode == "filter":
        rows = stat_rows("overall", "overall_ms")
        for step in range(1, 11):
            rows.append((f"step {step} mean (ms)", f"per_step_ms.{step}.mean"))
        rows.append(("Peak RSS (MiB)", "@peak_rss_mb"))
        return rows
    if mode == "animation":
        return [
            ("refresh (ms)", "refresh_ms"),
            ("frames", "frames"),
            ("dropped_frames", "dropped_frames"),
            ("duration (ms)", "duration_ms"),
        ] + stat_rows("interval", "interval_ms") + [("Peak RSS (MiB)", "@peak_rss_mb")]
    # memory
    return [
        ("switch mean (ms)", "switch_ms.mean"),
        ("switch p95 (ms)", "switch_ms.p95"),
        ("dialog open mean (ms)", "dialog_open_ms.mean"),
        ("dialog open p95 (ms)", "dialog_open_ms.p95"),
        ("dialog close mean (ms)", "dialog_close_ms.mean"),
        ("dialog close p95 (ms)", "dialog_close_ms.p95"),
        ("RSS after startup (MiB)", "@rss:after_startup"),
        ("RSS after screen switches (MiB)", "@rss:after_switches"),
        ("RSS after dialog cycles (MiB)", "@rss:after_dialogs"),
        ("Peak RSS (MiB)", "@peak_rss_mb"),
    ]


def log(message: str) -> None:
    print(message, flush=True)


def run_checked(cmd: list[str], cwd: Path) -> None:
    log(f"+ {' '.join(cmd)}  (cwd: {cwd})")
    result = subprocess.run(cmd, cwd=cwd, text=True, capture_output=True)
    if result.returncode != 0:
        log(result.stdout[-4000:])
        log(result.stderr[-4000:])
        raise SystemExit(f"build step failed: {' '.join(cmd)}")


def build_all() -> None:
    run_checked(["cargo", "build", "--release", "-p", "perf", "-p", "bench-rui"], ROOT)
    # NODE_ENV=production is set on this machine, which makes npm omit
    # devDependencies (vite); --include=dev overrides that.
    run_checked(["npm", "ci", "--include=dev"], TAURI_DIR)
    run_checked(["npm", "run", "build"], TAURI_DIR)
    # The frontend build must happen first: tauri-codegen embeds dist/ into
    # the binary at compile time.
    run_checked(["cargo", "build", "--release"], TAURI_SRC_TAURI)


def parse_cpu_time(field: str) -> float:
    """Parses macOS ps TIME ([[dd-]hh:]mm:ss.cc) into seconds."""
    text = field.strip()
    days = 0
    if "-" in text:
        day_part, text = text.split("-", 1)
        days = int(day_part)
    parts = text.split(":")
    seconds = float(parts[-1])
    minutes = int(parts[-2]) if len(parts) >= 2 else 0
    hours = int(parts[-3]) if len(parts) >= 3 else 0
    return days * 86400 + hours * 3600 + minutes * 60 + seconds


def ps_snapshot() -> dict[int, tuple[int, int, float, str]]:
    """Returns pid -> (ppid, rss_kb, cpu_seconds, comm) for all processes."""
    result = subprocess.run(
        ["ps", "-eo", "pid,ppid,rss,time,comm"],
        text=True,
        capture_output=True,
        check=True,
    )
    processes: dict[int, tuple[int, int, float, str]] = {}
    for line in result.stdout.splitlines()[1:]:
        fields = line.split(None, 4)
        if len(fields) < 5:
            continue
        try:
            pid = int(fields[0])
            ppid = int(fields[1])
            rss_kb = int(fields[2])
            cpu = parse_cpu_time(fields[3])
        except ValueError:
            continue
        processes[pid] = (ppid, rss_kb, cpu, fields[4])
    return processes


def webkit_pids(processes: dict[int, tuple[int, int, float, str]]) -> set[int]:
    return {pid for pid, (_, _, _, comm) in processes.items() if WEBKIT_MARKER in comm}


def descendants(root_pid: int, processes: dict[int, tuple[int, int, float, str]]) -> set[int]:
    children: dict[int, list[int]] = {}
    for pid, (ppid, _, _, _) in processes.items():
        children.setdefault(ppid, []).append(pid)
    found = {root_pid}
    stack = [root_pid]
    while stack:
        for child in children.get(stack.pop(), []):
            if child not in found:
                found.add(child)
                stack.append(child)
    return found


class Sampler:
    """Samples the attributed process set in a background thread.

    Each sample records the wall-clock time, the summed RSS of all attributed
    processes and the per-pid CPU time, so peak RSS, CPU deltas over any
    sub-window and RSS at marker times can be computed afterwards.
    """

    def __init__(self, root_pid: int, pre_launch_webkit: set[int], interval: float) -> None:
        self.root_pid = root_pid
        self.pre_launch_webkit = pre_launch_webkit
        self.interval = interval
        self.samples: list[tuple[float, int, dict[int, float]]] = []
        self._stop = threading.Event()
        self._thread = threading.Thread(target=self._run, daemon=True)

    def start(self) -> None:
        self._thread.start()

    def stop(self) -> None:
        self._stop.set()
        self._thread.join(timeout=5)

    def _run(self) -> None:
        while not self._stop.is_set():
            started = time.monotonic()
            try:
                processes = ps_snapshot()
            except subprocess.CalledProcessError:
                processes = {}
            attributed = descendants(self.root_pid, processes) | (
                webkit_pids(processes) - self.pre_launch_webkit
            )
            total_rss_kb = sum(processes[pid][1] for pid in attributed if pid in processes)
            cpu = {pid: processes[pid][2] for pid in attributed if pid in processes}
            self.samples.append((started, total_rss_kb, cpu))
            elapsed = time.monotonic() - started
            # Fast burst at the start so short-lived runs (startup mode)
            # are sampled at all; the steady-state interval keeps the
            # sampler's own load low during the measurement windows.
            wait = 0.05 if len(self.samples) < 16 else self.interval
            self._stop.wait(max(0.0, wait - elapsed))

    def peak_rss_mb(self) -> float:
        if not self.samples:
            return 0.0
        return max(sample[1] for sample in self.samples) / 1024.0

    def rss_at_mb(self, moment: float) -> float:
        """Median summed RSS in the second before `moment` (steady value)."""
        if not self.samples:
            return 0.0
        window = [sample for sample in self.samples if moment - 1.0 <= sample[0] <= moment]
        if not window:
            nearest = min(self.samples, key=lambda sample: abs(sample[0] - moment))
            return nearest[1] / 1024.0
        values = sorted(sample[1] for sample in window)
        return values[len(values) // 2] / 1024.0

    def cpu_delta_seconds(self, start: float, end: float) -> float:
        """CPU seconds accumulated by all attributed pids between two times.

        CPU time is monotonic per pid while it lives, so each pid's value is
        the maximum of its samples up to the moment (a monotonic envelope).
        This makes the delta robust against samples taken after a process
        exited (empty attributed set) and against occasional glitched ps
        readings; the result is never negative.
        """
        series: dict[int, list[tuple[float, float]]] = {}
        for moment, _rss, cpu in self.samples:
            for pid, value in cpu.items():
                series.setdefault(pid, []).append((moment, value))

        def at(pid_series: list[tuple[float, float]], moment: float) -> float:
            value = 0.0
            for sample_moment, sample_value in pid_series:
                if sample_moment > moment:
                    break
                if sample_value > value:
                    value = sample_value
            return value

        total = 0.0
        for pid_series in series.values():
            pid_series.sort()
            total += at(pid_series, end) - at(pid_series, start)
        return total

    def total_cpu_seconds(self) -> float:
        """Sum over pids of their maximum observed CPU time (monotonic envelope).

        Robust against the final sample being taken after the processes
        exited (empty attributed set).
        """
        best: dict[int, float] = {}
        for _moment, _rss, cpu in self.samples:
            for pid, value in cpu.items():
                if value > best.get(pid, 0.0):
                    best[pid] = value
        return sum(best.values())


def run_once(
    binary: Path,
    mode: str,
    arg: int | None,
    env_extra: dict[str, str],
    sample_interval: float,
    timeout: float,
) -> dict:
    cmd = [str(binary), mode] + ([str(arg)] if arg is not None else [])
    env = os.environ.copy()
    env.update(env_extra)
    pre_launch_webkit = webkit_pids(ps_snapshot())
    process = subprocess.Popen(
        cmd,
        cwd=binary.parent,
        env=env,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
    )
    # Timestamp every stdout line as it arrives so memory-mode markers can be
    # attributed to the RSS samples.
    lines: list[tuple[float, str]] = []

    def reader() -> None:
        assert process.stdout is not None
        for line in process.stdout:
            lines.append((time.monotonic(), line.rstrip("\n")))

    reader_thread = threading.Thread(target=reader, daemon=True)
    reader_thread.start()
    sampler = Sampler(process.pid, pre_launch_webkit, sample_interval)
    sampler.start()
    try:
        process.wait(timeout=timeout)
    except subprocess.TimeoutExpired:
        process.kill()
        process.wait()
        sampler.stop()
        reader_thread.join(timeout=2)
        stderr = process.stderr.read() if process.stderr else ""
        return {"error": f"timeout after {timeout}s", "stderr": stderr[-500:]}
    exit_time = time.monotonic()
    sampler.stop()
    reader_thread.join(timeout=2)
    stderr = process.stderr.read() if process.stderr else ""

    payloads: list[tuple[float, dict]] = []
    for moment, line in lines:
        if not line.startswith("{"):
            continue
        try:
            payloads.append((moment, json.loads(line)))
        except json.JSONDecodeError:
            continue
    final = next(
        ((moment, payload) for moment, payload in reversed(payloads) if "mark" not in payload),
        None,
    )
    if final is None:
        return {
            "error": f"no JSON line on stdout (exit {process.returncode})",
            "stderr": stderr[-500:],
        }
    _, payload = final
    if "error" in payload:
        return {"error": payload["error"], "stderr": stderr[-500:]}

    markers_rss = {
        str(payload["mark"]): sampler.rss_at_mb(moment)
        for moment, payload in payloads
        if "mark" in payload
    }
    return {
        "json": payload,
        "peak_rss_mb": sampler.peak_rss_mb(),
        "cpu_total_ms": sampler.total_cpu_seconds() * 1000.0,
        "exit_time": exit_time,
        "sampler": sampler,
        "markers_rss": markers_rss,
    }


def idle_cpu_ms(result: dict, seconds: int) -> float:
    """CPU time during the idle window, approximated as [exit - seconds, exit].

    Both apps exit immediately when the idle window ends, so the window aligns
    with the process exit up to one frame plus the report roundtrip.
    """
    sampler: Sampler = result["sampler"]
    exit_time = result["exit_time"]
    return sampler.cpu_delta_seconds(exit_time - seconds, exit_time) * 1000.0


def get_path(payload: dict, path: str):
    node = payload
    for part in path.split("."):
        if not isinstance(node, dict) or part not in node:
            raise KeyError(path)
        node = node[part]
    return node


def extract_row(result: dict, rows: list[tuple[str, str]], idle_seconds: int) -> dict[str, float]:
    row: dict[str, float] = {}
    payload = result["json"]
    for label, path in rows:
        try:
            if path == "@peak_rss_mb":
                row[label] = result["peak_rss_mb"]
            elif path == "@cpu_total_ms":
                row[label] = result["cpu_total_ms"]
            elif path == "@cpu_idle_ms":
                row[label] = idle_cpu_ms(result, idle_seconds)
            elif path.startswith("@rss:"):
                row[label] = result["markers_rss"].get(path[len("@rss:"):], float("nan"))
            else:
                row[label] = float(get_path(payload, path))
        except (KeyError, TypeError, ValueError):
            continue
    return row


def print_table(title: str, per_app: dict[str, dict[str, list[float]]], rows: list[tuple[str, str]]) -> None:
    log(f"### {title}")
    log("")
    header = "| Metric | " + " | ".join(
        f"{app} {stat}" for app in APP_NAMES for stat in ("Median", "Min", "Max")
    ) + " |"
    log(header)
    log("| --- | " + " | ".join(["---"] * (3 * len(APP_NAMES))) + " |")
    for label, _path in rows:
        cells = []
        for app in APP_NAMES:
            series = per_app.get(app, {}).get(label, [])
            if series:
                cells += [
                    f"{statistics.median(series):.3f}",
                    f"{min(series):.3f}",
                    f"{max(series):.3f}",
                ]
            else:
                cells += ["–", "–", "–"]
        log(f"| {label} | " + " | ".join(cells) + " |")
    log("")


def version_info() -> list[str]:
    lines = []

    def command_version(cmd: list[str]) -> str:
        try:
            return subprocess.run(cmd, text=True, capture_output=True, timeout=30).stdout.strip()
        except Exception:
            return "unknown"

    lines.append(f"- rustc: {command_version(['rustc', '--version'])}")
    lines.append(f"- node: {command_version(['node', '--version'])}")
    lines.append(f"- npm: {command_version(['npm', '--version'])}")
    lines.append(f"- python3: {platform.python_version()}")
    for package in ("react", "react-dom", "@tauri-apps/api", "vite"):
        path = TAURI_DIR / "node_modules" / package / "package.json"
        try:
            version = json.loads(path.read_text())["version"]
        except Exception:
            version = "unknown"
        lines.append(f"- {package}: {version}")
    lock = (TAURI_SRC_TAURI / "Cargo.lock").read_text()
    match = re.search(r'name = "tauri"\nversion = "([^"]+)"', lock)
    lines.append(f"- tauri (crate): {match.group(1) if match else 'unknown'}")
    return lines


def machine_info() -> list[str]:
    def sysctl(name: str) -> str:
        try:
            return subprocess.run(["sysctl", "-n", name], text=True, capture_output=True, timeout=10).stdout.strip()
        except Exception:
            return "unknown"

    mac_ver = platform.mac_ver()[0]
    uptime = subprocess.run(["uptime"], text=True, capture_output=True).stdout.strip()
    mem_bytes = int(sysctl("hw.memsize") or 0)
    return [
        f"- Machine: {sysctl('machdep.cpu.brand_string')}, {mem_bytes / 2**30:.0f} GB RAM",
        f"- macOS: {mac_ver} ({subprocess.run(['sw_vers', '-buildVersion'], text=True, capture_output=True).stdout.strip()})",
        f"- uptime at measurement time: `{uptime}`",
    ]


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--startup-runs", type=int, default=10)
    parser.add_argument("--scroll-runs", type=int, default=3)
    parser.add_argument("--scroll-frames", type=int, default=240)
    parser.add_argument("--idle-runs", type=int, default=3)
    parser.add_argument("--idle-seconds", type=int, default=5)
    parser.add_argument("--switch-runs", type=int, default=3)
    parser.add_argument("--switch-rounds", type=int, default=50)
    parser.add_argument("--mount-runs", type=int, default=3)
    parser.add_argument("--mount-cycles", type=int, default=100)
    parser.add_argument("--typing-runs", type=int, default=3)
    parser.add_argument("--filter-runs", type=int, default=3)
    parser.add_argument("--filter-rounds", type=int, default=5)
    parser.add_argument("--animation-runs", type=int, default=3)
    parser.add_argument("--animation-seconds", type=int, default=2)
    parser.add_argument("--memory-runs", type=int, default=1)
    parser.add_argument("--memory-switches", type=int, default=200)
    parser.add_argument("--memory-dialogs", type=int, default=1000)
    parser.add_argument("--sample-interval", type=float, default=0.25)
    parser.add_argument("--timeout", type=float, default=300.0)
    parser.add_argument("--skip-build", action="store_true")
    parser.add_argument(
        "--only",
        type=str,
        default=None,
        help="comma-separated list of modes to run (default: all)",
    )
    args = parser.parse_args()

    if not args.skip_build:
        build_all()

    for name, binary in [
        ("perf", PERF_BIN),
        ("bench-rui", BENCH_RUI_BIN),
        ("tauri-react", TAURI_BIN),
    ]:
        if not binary.exists():
            raise SystemExit(f"missing binary for {name}: {binary}")

    log(f"# Benchmark rust-ui vs. Tauri 2 + React — {time.strftime('%Y-%m-%d %H:%M:%S')}")
    log("")
    log("## Machine")
    log("")
    for line in machine_info():
        log(line)
    log("")
    log("## Versions")
    log("")
    for line in version_info():
        log(line)
    log("")

    log("## Binary sizes (Release)")
    log("")
    log("| Binary | Size (MiB) |")
    log("| --- | --- |")
    for name, binary in [
        ("perf (Legacy-UI)", PERF_BIN),
        ("bench-rui (Shell-UI)", BENCH_RUI_BIN),
        ("tauri-react (both UIs)", TAURI_BIN),
    ]:
        log(f"| {name} | {binary.stat().st_size / 2**20:.2f} |")
    log("")

    # (name, runs, positional arg, extra env, rui binary, rows)
    modes = [
        ("startup", args.startup_runs, None, {}, PERF_BIN, legacy_rows("startup")),
        ("scroll", args.scroll_runs, args.scroll_frames, {}, PERF_BIN, legacy_rows("scroll")),
        ("idle", args.idle_runs, args.idle_seconds, {}, PERF_BIN, legacy_rows("idle")),
        ("switch", args.switch_runs, args.switch_rounds, {}, BENCH_RUI_BIN, shell_rows("switch")),
        ("mount-unmount", args.mount_runs, args.mount_cycles, {}, BENCH_RUI_BIN, shell_rows("mount-unmount")),
        ("typing", args.typing_runs, None, {}, BENCH_RUI_BIN, shell_rows("typing")),
        ("filter", args.filter_runs, args.filter_rounds, {}, BENCH_RUI_BIN, shell_rows("filter")),
        ("animation", args.animation_runs, args.animation_seconds, {}, BENCH_RUI_BIN, shell_rows("animation")),
        (
            "memory",
            args.memory_runs,
            args.memory_switches,
            {"PERF_DIALOGS": str(args.memory_dialogs)},
            BENCH_RUI_BIN,
            shell_rows("memory"),
        ),
    ]

    failures = 0
    only = set(args.only.split(",")) if args.only else None
    for mode, runs, arg, env_extra, rui_binary, rows in modes:
        if only is not None and mode not in only:
            continue
        binaries = {"rust-ui": rui_binary, "tauri-react": TAURI_BIN}
        log(f"## Mode `{mode}`" + (f" (parameter: {arg})" if arg is not None else ""))
        log("")
        per_app_results: dict[str, list[dict]] = {app: [] for app in APP_NAMES}
        for repetition in range(runs):
            order = list(APP_NAMES) if repetition % 2 == 0 else list(reversed(APP_NAMES))
            for app in order:
                log(f"Run {repetition + 1}/{runs}: {app} {mode} ...")
                result = run_once(
                    binaries[app], mode, arg, env_extra, args.sample_interval, args.timeout
                )
                if "error" in result:
                    failures += 1
                    log(f"  ERROR: {result['error']} {result.get('stderr', '')}")
                else:
                    log(f"  {json.dumps(result['json'])}")
                    if result.get("markers_rss"):
                        log(f"  Marker RSS (MiB): {json.dumps(result['markers_rss'])}")
                per_app_results[app].append(result)
        per_app_metrics: dict[str, dict[str, list[float]]] = {app: {} for app in APP_NAMES}
        for app in APP_NAMES:
            for result in per_app_results[app]:
                if "error" in result:
                    continue
                for label, value in extract_row(result, rows, args.idle_seconds).items():
                    per_app_metrics[app].setdefault(label, []).append(value)
        count = f"{runs} {'run' if runs == 1 else 'runs'} per app"
        print_table(f"Mode `{mode}`, {count}", per_app_metrics, rows)

    if only is None or "resize" in only:
        log("## Mode `resize`")
        log("")
        log(
            "Skipped on both sides: the rust-ui platform offers no "
            "programmatic window resize (only interactive drag-resize), "
            "so there is no equivalent measurement on both sides. "
            "See docs/content/5.reference/benchmark-tauri-react.md."
        )
        log("")

    if failures:
        log(f"{failures} runs failed.")
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
