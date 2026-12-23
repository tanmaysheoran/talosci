from __future__ import annotations

import json
import os
import queue
import re
import secrets
import signal
import subprocess
import threading
import time
from dataclasses import dataclass, field
from pathlib import Path

import archive
from cases import TEST_NAME

BOOT_SECONDS = 180
SCENARIO_SECONDS = 300
EXIT_SECONDS = 30
MODES = ("prepare", "restore", "exercise", "verify", "damage", "poweroff")
STARTED = {"start", "manifest", "restored", "inspected", "damaged", "finished"}


class GuestFailure(RuntimeError):
    pass


@dataclass
class Boot:
    events: list[dict] = field(default_factory=list)
    returncode: int | None = None
    killed: bool = False
    kill_milliseconds: float | None = None

    def find(self, name: str) -> dict | None:
        return next((event for event in self.events if event["event"] == name), None)

    def require(self, name: str) -> dict:
        event = self.find(name)
        if event is None:
            raise GuestFailure(f"the guest never reported '{name}'")
        return event

    def summary(self) -> str:
        return ", ".join(event["event"] for event in self.events) or "no events"


def accelerator() -> str:
    return "kvm" if os.access("/dev/kvm", os.R_OK | os.W_OK) else "tcg"


def qemu_version() -> str:
    try:
        listed = subprocess.run(
            ["qemu-system-x86_64", "--version"], check=True, capture_output=True, text=True
        )
    except FileNotFoundError as exc:
        raise GuestFailure("required tool 'qemu-system-x86_64' is not installed") from exc
    return listed.stdout.splitlines()[0]


def parse_event(line: str, nonce: str, case_id: str) -> dict | None:
    prefix, separator, body = line.partition("TALOS ")
    if not separator:
        return None
    if prefix.strip():
        raise GuestFailure(f"unexpected data before an event: {prefix.strip()[:80]}")
    try:
        event = json.loads(body)
    except ValueError as exc:
        raise GuestFailure("the guest sent a malformed event") from exc
    if event.get("nonce") != nonce:
        raise GuestFailure("an event carries the nonce of another boot")
    if event.get("case_id") != case_id:
        raise GuestFailure("an event names another case")
    return event


def command(kernel: Path, initrd: Path, image: Path, console: Path, arguments: str) -> list[str]:
    return [
        "qemu-system-x86_64", "-machine", "q35", "-accel", accelerator(), "-cpu", "max",
        "-smp", "2", "-m", "2048", "-nodefaults", "-display", "none", "-no-reboot",
        "-monitor", "none", "-nic", "none", "-kernel", str(kernel), "-initrd", str(initrd),
        "-append", arguments, "-serial", f"file:{console}", "-serial", "stdio",
        "-drive", f"file={image},format=raw,if=virtio,cache=none",
    ]


class Machine:
    def __init__(self, guest: Path, filesystem: str, identity: str):
        self.guest = guest
        self.filesystem = filesystem
        self.identity = identity

    def boot(
        self,
        image: Path,
        mode: str,
        case_id: str,
        directory: Path,
        *,
        files: dict[str, bytes] | None = None,
        stop_at: str | None = None,
        test: str = TEST_NAME,
        filesystem: str | None = None,
        identity: str | None = None,
    ) -> Boot:
        if mode not in MODES or not re.fullmatch(r"[A-Za-z0-9-]+", case_id):
            raise GuestFailure(f"invalid guest request '{mode} {case_id}'")
        nonce = secrets.token_hex(16)
        initrd = directory / f"{mode}.cpio"
        extra = [archive.file(name, data) for name, data in (files or {}).items()]
        initrd.write_bytes((self.guest / "initramfs.cpio").read_bytes() + archive.pack(extra))
        arguments = (
            f"console=ttyS0 panic=1 rdinit=/init talos_mode={mode} talos_case={case_id} "
            f"talos_nonce={nonce} talos_test={test} talos_fs={filesystem or self.filesystem} "
            f"talos_uuid={identity or self.identity}"
        )
        launch = command(
            self.guest / "vmlinuz", initrd, image, directory / f"{mode}-console.log", arguments
        )
        with (directory / f"{mode}-qemu.log").open("w") as errors:
            process = subprocess.Popen(
                launch, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=errors,
                text=True, errors="replace",
            )
        boot = Boot()
        try:
            self._watch(process, boot, nonce, case_id, stop_at)
            process.wait(timeout=EXIT_SECONDS)
        except subprocess.TimeoutExpired as exc:
            raise GuestFailure("QEMU did not exit after the guest finished") from exc
        finally:
            if process.poll() is None:
                process.kill()
            boot.returncode = process.wait()
            initrd.unlink()
            with (directory / f"{mode}-events.jsonl").open("w") as log:
                log.writelines(json.dumps(event) + "\n" for event in boot.events)
        if stop_at is not None and not (boot.killed and boot.returncode == -signal.SIGKILL):
            raise GuestFailure(f"the guest ended before '{stop_at}' ({boot.summary()})")
        return boot

    def _watch(self, process, boot: Boot, nonce: str, case_id: str, stop_at: str | None) -> None:
        lines: queue.Queue[tuple[float, str] | None] = queue.Queue()

        def read() -> None:
            with process.stdout as stream:
                for line in stream:
                    lines.put((time.monotonic(), line))
            lines.put(None)

        reader = threading.Thread(target=read, daemon=True)
        reader.start()
        started = time.monotonic()
        deadline, phase = started + BOOT_SECONDS, "boot"
        while True:
            try:
                item = lines.get(timeout=max(0.0, deadline - time.monotonic()))
            except queue.Empty as exc:
                raise GuestFailure(f"timed out during {phase} ({boot.summary()})") from exc
            if item is None:
                reader.join()
                return
            received, line = item
            if not line.endswith("\n"):
                raise GuestFailure("the event stream ended inside an event")
            event = parse_event(line, nonce, case_id)
            if event is None:
                continue
            if boot.killed:
                raise GuestFailure(f"'{event['event']}' followed the checkpoint")
            event["received_ms"] = round((received - started) * 1000, 1)
            boot.events.append(event)
            if event["event"] == "refused":
                raise GuestFailure(f"the guest refused to run: {event['reason']}")
            if phase == "boot" and event["event"] in STARTED | {"mounted"}:
                deadline, phase = time.monotonic() + SCENARIO_SECONDS, "scenario"
            if stop_at is not None and event["event"] == "checkpoint":
                if event["checkpoint"] != stop_at:
                    raise GuestFailure(f"unexpected checkpoint '{event['checkpoint']}'")
                process.kill()
                process.wait()
                boot.killed = True
                boot.kill_milliseconds = round((time.monotonic() - received) * 1000, 1)
