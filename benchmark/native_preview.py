#!/usr/bin/env python3
"""Reproducible native preview benchmark; no third-party packages, profiles or external pages."""
from __future__ import annotations

import argparse
import ctypes
import hashlib
import json
import os
import platform
import re
import statistics
import subprocess
import tempfile
import threading
import time
from pathlib import Path
from typing import Any

VIEWPORT = (1180, 760)
MAX_LINE_BYTES = 4096
MAX_OUTPUT_BYTES = 256 * 1024
EXPECTED_SMOKE = (("local:home", 0), ("local:guide", 320), ("local:home", 0), ("local:guide", 320))
SMOKE_DONE = "native-smoke passed: 4 real window presents, local navigation and scroll restoration"
SMOKE_DONE_MODERN = SMOKE_DONE + "; actual tab and zoom isolation"
EXPECTED_TAB_STATES = ((1, 0, 100), (2, 1, 125), (2, 0, 100), (2, 1, 125))
RENDER = re.compile(r"^rendered real display list (\d+)x(\d+), commands=(\d+), glyphs=(\d+), framebuffer=([0-9a-fA-F]+)$")
VERSION = re.compile(r"^space-browser (\d+\.\d+\.\d+(?:[-+][A-Za-z0-9.\-]+)?) \((local|[0-9a-f]{12})\)$")
HEX = re.compile(r"^[0-9a-fA-F]{1,128}$")


def ms(start: int, end: int) -> float:
    return round((end - start) / 1_000_000, 3)


class Capture:
    """Drain output without unbounded capture or printing arbitrary paths/content."""
    def __init__(self) -> None:
        self.lock = threading.Lock()
        self.lines: list[tuple[int, str]] = []
        self.truncated = False

    def read(self, stream: Any) -> None:
        total = 0
        while True:
            raw = stream.readline(MAX_LINE_BYTES + 1)
            if not raw:
                break
            total += len(raw)
            now = time.perf_counter_ns()
            with self.lock:
                if total > MAX_OUTPUT_BYTES or len(raw) > MAX_LINE_BYTES:
                    self.truncated = True
                    continue
                if not self.truncated:
                    self.lines.append((now, raw.decode("utf-8", "replace").strip()))

    def first_marker(self, mode: str) -> int | None:
        with self.lock:
            for stamp, line in self.lines:
                if mode == "smoke" and line.startswith("native-present frame=1 "):
                    return stamp
                if mode == "ppm" and RENDER.fullmatch(line):
                    return stamp
        return None


class WindowsMetrics:
    """Windows kernel counters for exactly this subprocess (not browser process tree)."""
    backend = "windows-process-counters"

    def __init__(self, process: subprocess.Popen[bytes]) -> None:
        from ctypes import wintypes
        class Counters(ctypes.Structure):
            _fields_ = [("cb", wintypes.DWORD), ("PageFaultCount", wintypes.DWORD)] + [
                (name, ctypes.c_size_t) for name in (
                    "PeakWorkingSetSize", "WorkingSetSize", "QuotaPeakPagedPoolUsage", "QuotaPagedPoolUsage",
                    "QuotaPeakNonPagedPoolUsage", "QuotaNonPagedPoolUsage", "PagefileUsage", "PeakPagefileUsage", "PrivateUsage"
                )]
        self.counters = Counters
        self.filetime = wintypes.FILETIME
        self.kernel = ctypes.WinDLL("kernel32", use_last_error=True)
        self.psapi = ctypes.WinDLL("psapi", use_last_error=True)
        self.memory = self.psapi.GetProcessMemoryInfo
        self.memory.argtypes = [wintypes.HANDLE, ctypes.POINTER(Counters), wintypes.DWORD]
        self.memory.restype = wintypes.BOOL
        self.times = self.kernel.GetProcessTimes
        self.times.argtypes = [wintypes.HANDLE] + [ctypes.POINTER(wintypes.FILETIME)] * 4
        self.times.restype = wintypes.BOOL
        # CPython Windows Popen owns this exact CreateProcess handle and keeps it through wait.
        # Never reopen a PID that could have been reused; never close another party's handle.
        self.handle = wintypes.HANDLE(int(process._handle))  # type: ignore[attr-defined]

    def sample(self) -> dict[str, int] | None:
        data = self.counters()
        data.cb = ctypes.sizeof(data)
        if not self.memory(self.handle, ctypes.byref(data), data.cb):
            return None
        return {
            "working_set_bytes": data.WorkingSetSize,
            "private_bytes": data.PrivateUsage,
            "kernel_peak_working_set_bytes": data.PeakWorkingSetSize,
            "kernel_peak_commit_charge_bytes": data.PeakPagefileUsage,
        }

    def cpu_ms(self) -> float | None:
        creation, exit_time, kernel, user = (self.filetime() for _ in range(4))
        if not self.times(self.handle, ctypes.byref(creation), ctypes.byref(exit_time), ctypes.byref(kernel), ctypes.byref(user)):
            return None
        ticks = sum((x.dwHighDateTime << 32) | x.dwLowDateTime for x in (kernel, user))
        return round(ticks / 10_000, 3)  # FILETIME units are 100ns


class PosixMetrics:
    """Portable fallback; Linux RSS/HWM only, not Windows private commit equivalence."""
    backend = "posix-child-cpu-linux-rss-if-available"

    def __init__(self, process: subprocess.Popen[bytes], before_cpu: float) -> None:
        self.pid = process.pid
        self.before_cpu = before_cpu

    def sample(self) -> dict[str, int] | None:
        try:
            text = Path(f"/proc/{self.pid}/status").read_text(encoding="utf-8")
        except OSError:
            return None
        result = {}
        for name, key in (("VmRSS", "working_set_bytes"), ("VmHWM", "kernel_peak_working_set_bytes")):
            match = re.search(rf"^{name}:\s+(\d+) kB$", text, re.MULTILINE)
            if match:
                result[key] = int(match[1]) * 1024
        return result or None

    def cpu_ms(self) -> float:
        return round(max(0.0, child_cpu_seconds() - self.before_cpu) * 1000, 3)


def child_cpu_seconds() -> float:
    if os.name == "nt":
        return 0.0
    import resource
    usage = resource.getrusage(resource.RUSAGE_CHILDREN)
    return usage.ru_utime + usage.ru_stime


def metric_backend(process: subprocess.Popen[bytes], before_cpu: float) -> WindowsMetrics | PosixMetrics:
    return WindowsMetrics(process) if os.name == "nt" else PosixMetrics(process, before_cpu)


def verify_ppm(path: Path, viewport: tuple[int, int] = VIEWPORT) -> dict[str, Any]:
    """Validate complete P6 artifact, exact viewport, byte count and nonuniform RGB pixels."""
    expected = viewport[0] * viewport[1] * 3
    if path.is_symlink() or not path.is_file():
        raise ValueError("PPM is not a regular artifact")
    if path.stat().st_size > expected + 4096:
        raise ValueError("PPM exceeds expected dimensions")
    with path.open("rb") as stream:
        raw = stream.read(expected + 4097)
    if len(raw) > expected + 4096:
        raise ValueError("PPM exceeds bounded artifact size")
    header = re.match(rb"^P6[ \t\r\n]+(\d+)[ \t\r\n]+(\d+)[ \t\r\n]+255(?:\r\n|[ \t\r\n])", raw)
    if not header or (int(header[1]), int(header[2])) != viewport:
        raise ValueError("PPM header/viewport invalid")
    pixels = raw[header.end():]
    if len(pixels) != expected or not pixels or pixels == pixels[:3] * (expected // 3):
        raise ValueError("PPM incomplete or uniform")
    return {"width": viewport[0], "height": viewport[1], "ppm_sha256": hashlib.sha256(raw).hexdigest(),
            "pixel_sha256": hashlib.sha256(pixels).hexdigest(), "pixel_bytes": len(pixels)}


def parse_smoke(lines: list[tuple[int, str]]) -> tuple[int, dict[str, Any]]:
    presents = []
    done_stamp = None
    done_kind = None
    for stamp, line in lines:
        if line in (SMOKE_DONE, SMOKE_DONE_MODERN):
            if done_stamp is not None:
                raise ValueError("duplicate smoke completion receipt")
            done_stamp = stamp
            done_kind = "tabs_zoom" if line == SMOKE_DONE_MODERN else "legacy"
        if not line.startswith("native-present "):
            continue
        fields = dict(re.findall(r"([a-z_]+)=([^\s]+)", line))
        try:
            frame, scroll, commands = (int(fields[name]) for name in ("frame", "scroll", "visible_commands"))
            page, digest = fields["page"], fields["framebuffer"]
            if commands <= 0 or not HEX.fullmatch(digest):
                raise ValueError("invalid frame receipt")
            dims = None
            if {"width", "height", "css_width", "css_height", "scale"}.issubset(fields):
                width, height, css_width, css_height = (int(fields[n]) for n in ("width", "height", "css_width", "css_height"))
                scale = float(fields["scale"])
                if min(width, height, css_width, css_height) <= 0 or not 0 < scale <= 16:
                    raise ValueError("invalid viewport receipt")
                dims = {"device_width": width, "device_height": height, "css_width": css_width, "css_height": css_height, "scale": scale}
            state = None
            if {"tabs", "active_tab", "zoom"} & fields.keys():
                tabs, active, zoom = (int(fields[name]) for name in ("tabs", "active_tab", "zoom"))
                if tabs <= 0 or not 0 <= active < tabs or zoom <= 0:
                    raise ValueError("invalid native tab/zoom receipt")
                state = (tabs, active, zoom)
            presents.append((stamp, frame, page, scroll, commands, digest.lower(), dims, state))
        except (ValueError, KeyError) as exc:
            raise ValueError("malformed native present") from exc
    if done_stamp is None or len(presents) != 4 or done_stamp < presents[-1][0]:
        raise ValueError("native smoke did not verify four presents")
    if [(p[2], p[3]) for p in presents] != list(EXPECTED_SMOKE) or [p[1] for p in presents] != [1,2,3,4]:
        raise ValueError("native smoke navigation/scroll mismatched")
    viewport = presents[0][6]
    sequence = [p[6] for p in presents]
    states = [p[7] for p in presents]
    if done_kind == "tabs_zoom" and states != list(EXPECTED_TAB_STATES):
        raise ValueError("native tab/zoom sequence mismatched")
    if any(state is not None for state in states) and any(state is None for state in states):
        raise ValueError("incomplete tab/zoom sequence")
    same_view = viewport is not None and all(p[6] == viewport for p in presents)
    return presents[0][0], {"present_count": 4, "framebuffer_hashes": [p[5] for p in presents],
                           "visible_commands": [p[4] for p in presents], "viewport": viewport,
                           "viewport_sequence": sequence if all(v is not None for v in sequence) else None,
                           "tab_state_sequence": [list(x) for x in states] if all(x is not None for x in states) else None,
                           "receipt_kind": done_kind, "viewport_constant": same_view}


def parse_render(lines: list[tuple[int, str]], path: Path) -> tuple[int, dict[str, Any]]:
    received = [(stamp, RENDER.fullmatch(line)) for stamp, line in lines if RENDER.fullmatch(line)]
    if len(received) != 1:
        raise ValueError("missing real display-list receipt")
    stamp, m = received[0]
    assert m is not None
    if (int(m[1]),int(m[2])) != VIEWPORT or int(m[3]) <= 0 or int(m[4]) <= 0:
        raise ValueError("render receipt viewport/commands invalid")
    verified = verify_ppm(path)
    verified.update({"commands": int(m[3]), "glyphs": int(m[4]), "reported_framebuffer_hash": m[5].lower(),
                     "viewport": {"device_width": VIEWPORT[0], "device_height": VIEWPORT[1], "css_width": None, "css_height": None, "scale": 1.0, "document_css_viewport_reported": False}})
    return stamp, verified


def trial(command: list[str], mode: str, cwd: Path, env: dict[str, str], timeout: float,
          sample_ms: int, ppm_path: Path | None = None) -> dict[str, Any]:
    """Run only the requested child; sample its memory, verify receipts before reporting timings."""
    before_cpu = child_cpu_seconds()
    capture = Capture()
    start = time.perf_counter_ns()
    process = subprocess.Popen(command, cwd=cwd, env=env, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    assert process.stdout is not None
    reader = threading.Thread(target=capture.read, args=(process.stdout,), daemon=True)
    reader.start()
    counters = metric_backend(process, before_cpu)
    samples = 0
    peaks: dict[str, int] = {}
    first_sample: dict[str, Any] | None = None
    timed_out = False
    deadline = start + int(timeout * 1_000_000_000)
    while True:
        sample = counters.sample()
        now = time.perf_counter_ns()
        if sample:
            samples += 1
            for key, value in sample.items():
                peaks[key] = max(peaks.get(key, 0), value)
            marker = capture.first_marker(mode)
            if marker is not None and now >= marker and first_sample is None:
                first_sample = {**sample, "offset_after_marker_ms": ms(marker, now)}
        if process.poll() is not None:
            break
        if now >= deadline:
            timed_out = True
            process.kill()  # only this disposable benchmark child, never other browser processes
            process.wait(timeout=5)
            break
        time.sleep(sample_ms / 1000)
    ended = time.perf_counter_ns()
    cpu = counters.cpu_ms()
    reader.join(timeout=2)
    alive = reader.is_alive()
    if not alive:
        process.stdout.close()
    result: dict[str, Any] = {
        "mode": mode, "ok": False, "comparable_viewport": False,
        "exit_code": process.returncode, "timed_out": timed_out, "wall_ms": ms(start, ended),
        "startup_to_verified_first_present_ms": None, "startup_to_verified_ppm_receipt_ms": None,
        "memory_backend": counters.backend, "memory_samples": samples, "sample_interval_ms": sample_ms,
        "peak_sampled_working_set_bytes": peaks.get("working_set_bytes"),
        "peak_sampled_private_bytes": peaks.get("private_bytes"),
        "kernel_peak_working_set_bytes_observed": peaks.get("kernel_peak_working_set_bytes"),
        "kernel_peak_commit_charge_bytes_observed": peaks.get("kernel_peak_commit_charge_bytes"),
        "first_receipt_memory_sample": first_sample, "process_cpu_ms": cpu,
    }
    if process.returncode != 0 or timed_out or alive or capture.truncated:
        result["failure"] = "process_failed_or_receipt_incomplete"
        return result
    try:
        if mode == "smoke":
            stamp, proof = parse_smoke(capture.lines)
            result["startup_to_verified_first_present_ms"] = ms(start, stamp)
            result["comparable_viewport"] = proof["viewport_sequence"] is not None
        else:
            if ppm_path is None:
                raise ValueError("missing artifact")
            stamp, proof = parse_render(capture.lines, ppm_path)
            result["startup_to_verified_ppm_receipt_ms"] = ms(start, stamp)
            result["comparable_viewport"] = True
        result.update(proof=proof, ok=True)
    except (ValueError, OSError):
        result["failure"] = "frame_receipt_or_pixels_not_verified"
    return result


def isolated_env(root: Path) -> dict[str, str]:
    env = os.environ.copy()
    # Use the release's trusted installed system font selection, not an inherited user override.
    env.pop("SPACE_BROWSER_FONT", None)
    for key in ("HOME", "USERPROFILE", "APPDATA", "LOCALAPPDATA", "XDG_CONFIG_HOME", "XDG_CACHE_HOME", "XDG_DATA_HOME", "TEMP", "TMP", "TMPDIR"):
        path = root / key.lower()
        path.mkdir(parents=True, exist_ok=True)
        env[key] = str(path)
    return env


def file_hash(path: Path) -> str:
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def hardware_family() -> dict[str, Any]:
    vendor_text = os.environ.get("PROCESSOR_IDENTIFIER", "")
    vendor = "AMD" if "AuthenticAMD" in vendor_text else "Intel" if "GenuineIntel" in vendor_text else None
    return {"os_family": platform.system(), "architecture": platform.machine(), "logical_cpus": os.cpu_count(), "cpu_vendor_family": vendor}


def version(binary: Path, cwd: Path, env: dict[str, str]) -> dict[str, str]:
    completed = subprocess.run([str(binary), "--version"], cwd=cwd, env=env, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=10)
    match = VERSION.fullmatch(completed.stdout.decode("utf-8", "replace").strip())
    if completed.returncode != 0 or match is None:
        raise ValueError("not a verified Space Browser version receipt")
    return {"version": match[1], "build": match[2]}


def comparison_workload(mode: str, proof: dict[str, Any]) -> Any:
    # A zoomed guide is expected to differ from home *within* one full
    # modern smoke. Compare the exact ordered per-frame dimensions, zoom,
    # and tab state across complete trials; never mix the legacy scenario.
    if mode == "smoke":
        return {"viewport_sequence": proof["viewport_sequence"],
                "tab_state_sequence": proof["tab_state_sequence"],
                "receipt_kind": proof["receipt_kind"]}
    return proof["viewport"]


def summary(trials: list[dict[str, Any]], mode: str) -> dict[str, Any]:
    rows = [t for t in trials if t["mode"] == mode]
    comparable = [t for t in rows if t["ok"] and t["comparable_viewport"]]
    hashes = [tuple(t["proof"]["framebuffer_hashes"]) if mode == "smoke" else t["proof"]["pixel_sha256"] for t in comparable]
    consistent = len(set(hashes)) <= 1 if hashes else None
    def metrics_for(rows_for_metrics: list[dict[str, Any]]) -> dict[str, Any]:
        metrics = {}
        for name in ("startup_to_verified_first_present_ms", "startup_to_verified_ppm_receipt_ms", "wall_ms", "process_cpu_ms", "peak_sampled_working_set_bytes", "peak_sampled_private_bytes", "kernel_peak_working_set_bytes_observed"):
            values = [t[name] for t in rows_for_metrics if t[name] is not None]
            if values:
                metrics[name] = {"n": len(values), "median": statistics.median(values), "min": min(values), "max": max(values)}
        return metrics
    metrics = metrics_for(comparable)
    return {"runs": len(rows), "verified": sum(t["ok"] for t in rows), "same_viewport": len(comparable),
            "fixture_output_consistent": consistent, "metrics_same_viewport": metrics,
            "fresh_profile_first_process": metrics_for([t for t in comparable if t["iteration"] == 1]),
            "repeated_same_profile": metrics_for([t for t in comparable if t["iteration"] > 1]),
            "repeatable_same_workload": bool(rows) and len(comparable) == len(rows) and consistent is True}


def benchmark(binary: Path, modes: list[str], runs: int, timeout: float, sample_ms: int, fixture_dir: Path | None = None, build_profile: str = "unknown") -> dict[str, Any]:
    if not binary.is_file() or binary.name.lower() not in ("space-browser.exe", "space-browser"):
        raise ValueError("select the built Space Browser native executable")
    before = binary.stat()
    results = []
    with tempfile.TemporaryDirectory(prefix="space-browser-benchmark-") as temporary:
        root = Path(temporary)
        baselines = {}
        for mode in modes:
            profile_root = root / mode
            profile_root.mkdir()
            env = isolated_env(profile_root)
            for index in range(runs):
                ppm = root / f"render-{index}.ppm" if mode == "ppm" else None
                command = [str(binary), "--smoke"] if mode == "smoke" else [str(binary), "--render-ppm", str(ppm)]
                result = trial(command, mode, root, env, timeout, sample_ms, ppm)
                result.update(iteration=index + 1, cache_condition="fresh_isolated_profile_first_process" if index == 0 else "repeat_same_isolated_profile", os_cache="uncontrolled")
                if result["ok"] and result["comparable_viewport"]:
                    actual = comparison_workload(mode, result["proof"])
                    baseline = baselines.setdefault(mode, actual)
                    result["comparable_viewport"] = actual == baseline
                results.append(result)
                if ppm is not None:
                    ppm.unlink(missing_ok=True)
        # Version and binary hash AFTER timed runs, so harness does not pre-read the executable.
        build = version(binary, root, env)
        after = binary.stat()
        if (before.st_size, before.st_mtime_ns, before.st_ino) != (after.st_size, after.st_mtime_ns, after.st_ino):
            raise ValueError("binary changed during benchmark")
        build["sha256"] = file_hash(binary)
        build["declared_profile"] = build_profile
    refs = {}
    if fixture_dir is not None:
        for name in ("home.html", "layout.html", "guide.html"):
            path = fixture_dir / name
            if path.is_file() and not path.is_symlink():
                refs[name] = file_hash(path)
    return {"schema_version": 2, "benchmark": "native-preview-local-fixtures", "hardware_family": hardware_family(),
            "binary": build, "viewport_baselines": baselines, "headless_target_viewport": {"device_width": VIEWPORT[0], "device_height": VIEWPORT[1], "css_width": None, "css_height": None, "scale": 1.0, "document_css_viewport_reported": False},
            "checkout_fixture_reference_hashes": refs, "trials": results, "summary": {mode: summary(results, mode) for mode in modes},
            "limits": {"timeout_seconds": timeout, "sample_interval_ms": sample_ms, "process_scope": "single_subprocess_not_process_tree", "os_cache_controlled": False}}


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--mode", choices=("smoke", "ppm", "both"), default="ppm")
    parser.add_argument("--runs", type=int, default=5)
    parser.add_argument("--timeout", type=float, default=20)
    parser.add_argument("--sample-ms", type=int, default=10)
    parser.add_argument("--build-profile", choices=("debug", "release", "unknown"), default="unknown", help="declare exact build profile; debug is not release performance")
    parser.add_argument("--fixture-dir", type=Path, help="optional repository fixture directory (only home/layout/guide hashes)")
    parser.add_argument("--output", type=Path, help="optional JSON output file; otherwise stdout")
    args = parser.parse_args()
    if not 1 <= args.runs <= 20 or not 1 <= args.timeout <= 120 or not 5 <= args.sample_ms <= 1000:
        parser.error("runs 1..20, timeout 1..120 seconds, sampling 5..1000 ms")
    modes = ["smoke", "ppm"] if args.mode == "both" else [args.mode]
    try:
        report = benchmark(args.binary.resolve(), modes, args.runs, args.timeout, args.sample_ms, args.fixture_dir, args.build_profile)
    except (OSError, ValueError, subprocess.SubprocessError):
        parser.exit(2, "benchmark failed: executable, timeout or receipt validation error\n")
    encoded = json.dumps(report, indent=2, allow_nan=False) + "\n"
    if args.output:
        args.output.write_text(encoded, encoding="utf-8")
    else:
        print(encoded, end="")
    return 0 if all(row["ok"] for row in report["trials"]) else 1


if __name__ == "__main__":
    raise SystemExit(main())
