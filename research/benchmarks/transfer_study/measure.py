from __future__ import annotations

import json
import os
import statistics
import subprocess
import sys
import tempfile
import threading
import time
from dataclasses import dataclass, field
from pathlib import Path
from typing import Self

from .custody import PACKAGE, StudyError

LAUNCHER = PACKAGE / "launcher.py"
SETTLE_SECONDS = 30.0
TAIL = 2000
SUMMED = ("user_s", "sys_s", "read_bytes", "write_bytes", "major_faults")
TICK = os.sysconf("SC_CLK_TCK")


@dataclass
class Command:
    argv: list[str]
    cwd: Path
    env: dict[str, str]
    extra: dict[str, str] = field(default_factory=dict)


def evict(roots) -> dict:
    os.sync()
    files = skipped = 0
    for root in map(Path, roots):
        for parent, _, names in os.walk(root):
            for name in names:
                try:
                    flags = os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK
                    fd = os.open(os.path.join(parent, name), flags)
                except OSError:
                    skipped += 1
                    continue
                try:
                    os.posix_fadvise(fd, 0, 0, os.POSIX_FADV_DONTNEED)
                finally:
                    os.close(fd)
                files += 1
    return {"files": files, "skipped": skipped}


class SpaceSampler:
    def __init__(self, path: Path, interval: float = 0.05) -> None:
        self.path = path
        self.interval = interval
        self.stop = threading.Event()
        self.before = self.low = self._free()
        self.thread = threading.Thread(target=self._poll, daemon=True)

    def _free(self) -> int:
        info = os.statvfs(self.path)
        return info.f_bavail * info.f_frsize

    def _poll(self) -> None:
        while not self.stop.wait(self.interval):
            self.low = min(self.low, self._free())

    def __enter__(self) -> Self:
        self.thread.start()
        return self

    def __exit__(self, *_exc) -> None:
        self.stop.set()
        self.thread.join()
        self.low = min(self.low, self._free())

    @property
    def high_water(self) -> int:
        return max(0, self.before - self.low)


class ProcessCounters:
    def __init__(self, pid: int) -> None:
        self.proc = Path(f"/proc/{pid}")

    def begin(self) -> dict:
        try:
            (self.proc / "clear_refs").write_text("5")
            reset = True
        except OSError:
            reset = False
        return {"reset": reset, **self.read()}

    def read(self) -> dict:
        fields = (self.proc / "stat").read_text().rsplit(")", 1)[1].split()
        rows = dict(line.split(":", 1) for line in (self.proc / "status").read_text().splitlines())
        usage = dict(line.split(": ", 1) for line in (self.proc / "io").read_text().splitlines())
        return {
            "cpu_s": sum(int(value) for value in fields[11:15]) / TICK,
            "peak_rss_bytes": int(rows["VmHWM"].split()[0]) * 1024,
            "read_bytes": int(usage["read_bytes"]),
            "write_bytes": int(usage["write_bytes"]),
        }

    def finish(self, before: dict) -> dict:
        after = self.read()
        return {
            **{key: after[key] - before[key] for key in ("cpu_s", "read_bytes", "write_bytes")},
            "peak_rss_bytes": after["peak_rss_bytes"] if before["reset"] else None,
            "cpu_resolution_s": 1 / TICK,
            "scope": "server process, plus CPU and disk counters of reaped children",
        }


def check_timeout(seconds: float) -> float:
    if not 0 < seconds <= threading.TIMEOUT_MAX:
        raise StudyError("the timeout must be a finite, positive number of seconds")
    return seconds


def run(command: Command, scratch: Path, timeout: float) -> dict:
    check_timeout(timeout)
    with tempfile.TemporaryDirectory(dir=scratch, prefix="step-") as area:
        report = Path(area) / "usage.json"
        with (Path(area) / "out").open("w+b") as out, (Path(area) / "err").open("w+b") as err:
            began = time.monotonic_ns()
            returncode, stalled = _supervise(command, report, timeout, out, err)
            finished = time.monotonic_ns()
            out.seek(0)
            err.seek(0)
            stdout = out.read().decode(errors="replace")
            stderr = err.read().decode(errors="replace")
        usage = json.loads(report.read_text()) if report.exists() and not stalled else {}
    started, ended = usage.get("started_ns", began), usage.get("ended_ns", finished)
    timed_out = usage.get("timed_out", stalled)
    code = usage.get("exit_code", returncode)
    category = "ok" if code == 0 and usage else "nonzero"
    if timed_out or (usage.get("background") and category == "ok"):
        category = "timeout" if timed_out else "background"
    counters = {} if timed_out else usage
    return {
        "argv": list(command.argv),
        "env": dict(command.extra),
        "started_ns": started,
        "ended_ns": ended,
        "wall_s": (ended - started) / 1e9,
        **{key: counters.get(key) for key in (*SUMMED, "max_rss_bytes", "rss_floor_bytes")},
        "exit_code": code,
        "category": category,
        "stdout": stdout,
        "stderr_tail": stderr[-TAIL:],
    }


def _supervise(command: Command, report: Path, timeout: float, out, err) -> tuple[int, bool]:
    watched, lifeline = os.pipe()
    launcher = [sys.executable, "-I", "-S", str(LAUNCHER), str(report), str(watched), str(timeout)]
    try:
        process = subprocess.Popen(
            [*launcher, *command.argv],
            cwd=command.cwd,
            env=command.env,
            stdin=subprocess.DEVNULL,
            stdout=out,
            stderr=err,
            start_new_session=True,
            pass_fds=(watched,),
        )
    except BaseException:
        os.close(lifeline)
        raise
    finally:
        os.close(watched)
    stalled = False
    try:
        process.wait(timeout + SETTLE_SECONDS)
    except subprocess.TimeoutExpired:
        stalled = True
    finally:
        os.close(lifeline)
        try:
            process.wait(SETTLE_SECONDS)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait()
    return process.returncode, stalled


def controls(scratch: Path, count: int = 15) -> dict:
    env = {"PATH": os.environ["PATH"], "HOME": str(scratch)}
    idle = [run(Command(["true"], scratch, env), scratch, 30.0) for _ in range(count)]
    if failed := next((step for step in idle if step["category"] != "ok"), None):
        raise StudyError(f"the launcher cannot measure an empty command: {_describe(failed)}")
    synced = []
    with tempfile.NamedTemporaryFile(dir=scratch) as stream:
        for _ in range(count):
            start = time.perf_counter()
            stream.write(b"\0" * 4096)
            stream.flush()
            os.fsync(stream.fileno())
            synced.append(time.perf_counter() - start)
        start = time.perf_counter()
        stream.write(bytes(8 << 20))
        stream.flush()
        os.fsync(stream.fileno())
        bulk = time.perf_counter() - start
    return {
        "empty_command_s": statistics.median(step["wall_s"] for step in idle),
        "launcher_rss_floor_bytes": max(step["rss_floor_bytes"] for step in idle),
        "fsync_4k_s": statistics.median(synced),
        "write_fsync_8m_s": bulk,
        "samples": count,
    }


def total(steps: list[dict], key: str, reduce=sum):
    values = [step[key] for step in steps]
    return None if not values or None in values else reduce(values)


class Meter:
    def __init__(self, scratch: Path, *, cache: str, timeout: float) -> None:
        self.scratch = scratch
        self.cache = cache
        self.timeout = timeout

    def measure(self, commands: list[Command], *, roots=(), service=None) -> dict:
        eviction = evict(roots) if self.cache == "evicted" else None
        window = service.open_window() if service else None
        steps = []
        with SpaceSampler(self.scratch) as space:
            for command in commands:
                steps.append(run(command, self.scratch, self.timeout))
                if steps[-1]["category"] != "ok":
                    break
        evidence = service.close_window(window) if service else {}
        failed = next((step for step in steps if step["category"] != "ok"), None)
        return {
            "ok": failed is None and len(steps) == len(commands) > 0,
            "category": failed["category"] if failed else "ok",
            "error": _describe(failed) if failed else None,
            "wall_s": total(steps, "wall_s"),
            "started_ns": steps[0]["started_ns"] if steps else None,
            "ended_ns": steps[-1]["ended_ns"] if steps else None,
            **{key: total(steps, key) for key in SUMMED},
            "max_rss_bytes": total(steps, "max_rss_bytes", max),
            "rss_floor_bytes": total(steps, "rss_floor_bytes", max),
            "disk_high_water_bytes": space.high_water,
            "cache": {"mode": self.cache, "evicted": eviction},
            **evidence,
            "steps": [{k: v for k, v in step.items() if k != "stdout"} for step in steps],
            "stdout": steps[-1]["stdout"] if steps else "",
        }


def _describe(step: dict) -> str:
    reasons = {"timeout": "timed out", "background": "left background work running"}
    reason = reasons.get(step["category"], f"exit {step['exit_code']}")
    return f"{' '.join(step['argv'][:4])}: {reason}: {step['stderr_tail'][-600:].strip()}"
