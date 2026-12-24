import ctypes
import json
import os
import select
import signal
import sys
import time

GRACE_SECONDS = 2.0
KILL_SECONDS = 10.0
POLL_SECONDS = 0.01
PR_SET_CHILD_SUBREAPER = 36


def own_peak_kib() -> int:
    with open("/proc/self/status") as stream:
        return next(int(line.split()[1]) for line in stream if line.startswith("VmHWM:"))


def adopt_orphans() -> None:
    signal.signal(signal.SIGCHLD, signal.SIG_DFL)
    libc = ctypes.CDLL(None, use_errno=True)
    if libc.prctl(PR_SET_CHILD_SUBREAPER, ctypes.c_ulong(1), 0, 0, 0):
        raise OSError(ctypes.get_errno(), "cannot supervise detached processes")


def children() -> list[int]:
    found = []
    for name in filter(str.isdigit, os.listdir("/proc")):
        try:
            with open(f"/proc/{name}/stat", "rb") as stream:
                parent = int(stream.read().rsplit(b")", 1)[1].split()[1])
        except (OSError, IndexError):
            continue
        if parent == os.getpid():
            found.append(int(name))
    return found


def reap(seconds: float, watched: list[int]) -> bool:
    until = time.monotonic() + seconds
    while True:
        try:
            pid, _ = os.waitpid(-1, os.WNOHANG)
        except ChildProcessError:
            return True
        pause = 0 if pid else POLL_SECONDS
        if time.monotonic() >= until or select.select(watched, [], [], pause)[0]:
            return False


def destroy() -> bool:
    until = time.monotonic() + KILL_SECONDS
    while time.monotonic() < until:
        for pid in children():
            try:
                os.kill(pid, signal.SIGKILL)
            except (PermissionError, ProcessLookupError):
                continue
        if reap(5 * POLL_SECONDS, []):
            return True
    return False


def main() -> int:
    report, lifeline, timeout = sys.argv[1], int(sys.argv[2]), float(sys.argv[3])
    argv = sys.argv[4:]
    os.set_inheritable(lifeline, False)
    adopt_orphans()
    floor = own_peak_kib()
    started = time.monotonic_ns()
    child = os.fork()
    if child == 0:
        try:
            os.setsid()
            os.execvpe(argv[0], argv, os.environ)
        except OSError as exc:
            os.write(2, f"cannot start {argv[0]}: {exc.strerror}\n".encode())
        os._exit(127)
    exited = os.pidfd_open(child)
    ready = select.select([exited, lifeline], [], [], timeout)[0]
    if exited not in ready:
        os.kill(child, signal.SIGKILL)
    _, status, usage = os.wait4(child, 0)
    ended = time.monotonic_ns()
    settled = exited in ready and reap(GRACE_SECONDS, [lifeline])
    if not settled and not destroy():
        os.write(2, b"the command left processes that could not be stopped\n")
    if exited not in ready and lifeline in ready:
        return 1
    code = os.waitstatus_to_exitcode(status)
    fd = os.open(report, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
    with os.fdopen(fd, "w") as stream:
        json.dump(
            {
                "started_ns": started,
                "ended_ns": ended,
                "timed_out": not ready,
                "background": bool(ready) and not settled,
                "exit_code": code,
                "user_s": usage.ru_utime,
                "sys_s": usage.ru_stime,
                "max_rss_bytes": usage.ru_maxrss * 1024,
                "rss_floor_bytes": floor * 1024,
                "read_bytes": usage.ru_inblock * 512,
                "write_bytes": usage.ru_oublock * 512,
                "major_faults": usage.ru_majflt,
            },
            stream,
        )
    return code if code >= 0 else 128 - code


raise SystemExit(main())
