from __future__ import annotations

import json
import shutil
import threading
from pathlib import Path

import images
from cases import (
    CASES,
    COMPLETED,
    SCHEMA_VERSION,
    Case,
    allowed_tips,
    candidate_tip,
    judge,
    old_tip,
)
from machine import Boot, GuestFailure, Machine

SLOW_KILL_MILLISECONDS = 1000


class Qualification:
    def __init__(self, machine: Machine, output: Path, environment: dict):
        self.machine = machine
        self.output = output
        self.environment = environment
        self.baseline = output / "baseline.img"
        self.manifest: dict = {}
        self._failure_kept = False
        self._lock = threading.Lock()

    def prepare(self) -> None:
        directory = self.output / "baseline"
        directory.mkdir()
        boot = self.machine.boot(self.baseline, "prepare", "setup", directory)
        self.manifest = boot.require("manifest")["sites"]
        require_clean_exit(boot)
        self.baseline.chmod(0o400)
        self.environment["mount_options"] = boot.require("mounted")["options"].split(",")
        self.environment["baseline_digest"] = images.digest(self.baseline)
        check = images.copy(self.baseline, directory / "restore.img")
        files = {"fixtures/expected.json": _encoded({"sites": self.manifest})}
        restored = self.machine.boot(check, "restore", "setup", directory, files=files)
        require_clean_exit(restored)
        self.environment["baseline_files"] = restored.require("restored")["verified_files"]
        check.unlink()
        (directory / "manifest.json").write_text(json.dumps(self.manifest, indent=1) + "\n")

    def expectation(self, case: Case, boot: Boot, checkpoint: dict) -> dict:
        generated = boot.find("generated")
        site = self.manifest[case.site][case.repository]
        source = self.manifest["local"]["work"]["state"]
        return {
            "case_id": case.id,
            "baseline": site["state"],
            "deferred": site["deferred"],
            "published": source,
            "source_tip": (self.manifest["ahead"]["work"]["state"]["tip"]
                           if case.id == "C33" else site.get("source_tip")),
            "output": checkpoint.get("output"),
            "candidate": checkpoint.get("candidate"),
            "generated": [generated["text"]] if generated else [],
        }

    def require_start(self, case: Case, boot: Boot) -> None:
        start = boot.require("start")
        if (start["site"], start["repository"]) != (case.site, case.repository):
            raise GuestFailure("the guest exercised another repository")
        if start["state"] != self.manifest[case.site][case.repository]["state"]:
            raise GuestFailure("the exercise did not start from the baseline")
        payload = boot.find("payload")
        if case.fresh_shard is not None and (
            payload is None or payload["fresh_shard"] != case.fresh_shard
        ):
            raise GuestFailure("the payload does not use the intended shard")

    def run_case(self, case_id: str, repetition: int) -> dict:
        case = CASES[case_id]
        directory = self.output / "cases" / f"{case_id}-{repetition}"
        directory.mkdir(parents=True)
        record = {
            "schema_version": SCHEMA_VERSION, "case_id": case_id, "repetition": repetition,
            **{name: self.environment[name] for name in (
                "revision", "source_digest", "run_id", "fixture_seed", "filesystem",
                "filesystem_uuid", "guest_kernel", "qemu_version", "accelerator", "cache_mode")},
            "checkpoint": case.checkpoint, "checkpoint_observed": False,
            "guest_killed_by_controller": False, "acknowledged": case.acknowledged,
            "result": "pending",
        }
        stopped = directory / "stopped.img"
        recovery = directory / "recovery.img"
        try:
            images.copy(self.baseline, stopped)
            expected = self._interrupt(case, stopped, directory, record)
            stopped.chmod(0o400)
            record["stopped_image_digest"] = images.digest(stopped)
            images.copy(stopped, recovery)
            record["recovery_image_digest"] = images.digest(recovery)
            self._recover(case, recovery, directory, record, expected)
            problems = judge(record, self.environment)
        except (GuestFailure, images.ImageError, OSError, KeyError) as exc:
            problems = [f"{type(exc).__name__}: {exc}"]
        record["problems"] = problems
        record["result"] = "failed" if problems else "passed"
        if problems:
            self._keep(stopped, record)
        for image in (stopped, recovery):
            image.unlink(missing_ok=True)
        (directory / "record.json").write_text(json.dumps(record, indent=2) + "\n")
        return record

    def _interrupt(self, case: Case, image: Path, directory: Path, record: dict) -> dict:
        boot = self.machine.boot(image, "exercise", case.id, directory, stop_at=case.checkpoint)
        self.require_start(case, boot)
        checkpoint = boot.require("checkpoint")
        baseline = self.manifest[case.site][case.repository]
        old = old_tip(case, baseline["state"])
        candidate = candidate_tip(case, self.manifest, checkpoint)
        if case.id == "C33" and checkpoint["output"]["candidate"] != candidate:
            raise GuestFailure("the publication returned another revision")
        record |= {
            "checkpoint_observed": True,
            "guest_killed_by_controller": boot.killed,
            "checkpoint_to_exit_ms": boot.kill_milliseconds,
            "delayed_kill": boot.kill_milliseconds > SLOW_KILL_MILLISECONDS,
            "exercise_boot_id": boot.require("boot")["boot_id"],
            "mount_options": boot.require("mounted")["options"].split(","),
            "checkpoint_trail": checkpoint["trail"],
            "old_tip": old, "candidate_tip": candidate,
            "allowed_tips": allowed_tips(case, old, candidate),
        }
        return self.expectation(case, boot, checkpoint)

    def _recover(
        self, case: Case, image: Path, directory: Path, record: dict, expected: dict
    ) -> None:
        (directory / "expected.json").write_text(json.dumps(expected, indent=1) + "\n")
        files = {"fixtures/expected.json": _encoded(expected)}
        boot = self.machine.boot(image, "verify", case.id, directory, files=files)
        record["recovery_boot_id"] = boot.require("boot")["boot_id"]
        raw = boot.require("inspected")
        integrity = boot.require("integrity")
        verified = boot.require("verified")
        retried = boot.require("retried")
        require_clean_exit(boot)
        record |= recovery_observations(raw, integrity, verified, retried)

    def _keep(self, image: Path, record: dict) -> None:
        with self._lock:
            if self._failure_kept or not image.exists():
                return
            self._failure_kept = True
        target = self.output / f"failed-{record['case_id']}-{record['repetition']}.img.zst"
        if images.preserve(image, target):
            record["preserved_image"] = target.name

    def complete_operation(self, directory: Path) -> tuple[Path, dict]:
        image = images.copy(self.baseline, directory / "completed.img")
        boot = self.machine.boot(image, "exercise", COMPLETED.id, directory)
        self.require_start(COMPLETED, boot)
        require_clean_exit(boot)
        return image, self.expectation(COMPLETED, boot, boot.require("completed"))

    def close(self) -> None:
        self.baseline.unlink(missing_ok=True)
        for directory in (self.output / "baseline", self.output / "controls"):
            for image in directory.glob("**/*.img"):
                image.unlink()


def _encoded(value: dict) -> bytes:
    return json.dumps(value).encode()


def recovery_observations(raw: dict, integrity: dict, verified: dict, retried: dict) -> dict:
    checks = {raw["raw"]["quick_check"], raw["raw"]["integrity_check"]}
    return {
        "recovered_tip": verified["recovered_tip"],
        "before_recovery": raw["raw"],
        "leftover_temporaries": raw["leftovers"],
        "stale_locks": integrity["stale_locks"],
        "sqlite_check": "ok" if checks == {"ok"} else "failed",
        "required_missing": integrity["required_missing"],
        "expected_deferred": sorted(integrity["expected_deferred"]),
        "actual_deferred": sorted(integrity["report"]["deferred"]),
        "unexpected_integrity_errors": integrity["unexpected"],
        "orphan_explanations": integrity["orphan_explanations"],
        "verified_files": verified["verified_files"],
        "verified_bytes": verified["verified_bytes"],
        "retried": retried["repeated"],
        "retry": {key: retried[key] for key in ("repeated", "collected", "cleared_locks")},
    }


def require_clean_exit(boot: Boot) -> None:
    status = boot.require("finished")["status"]
    if status != 0:
        raise GuestFailure(f"the guest test exited with status {status} ({boot.summary()})")
    boot.require("unmounted")
    if boot.returncode != 0:
        raise GuestFailure(f"QEMU exited with status {boot.returncode}")


def require_tools(filesystem: str) -> None:
    for tool in ("qemu-system-x86_64", f"mkfs.{filesystem}", "cp"):
        if shutil.which(tool) is None:
            raise images.ImageError(f"required tool '{tool}' is not installed")
