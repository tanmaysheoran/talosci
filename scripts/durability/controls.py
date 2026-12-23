from __future__ import annotations

import json
import uuid
from collections.abc import Callable
from pathlib import Path

import images
import verify
from cases import COMPLETED, FILESYSTEMS, MISSING_EVENT, judge
from machine import GuestFailure
from qualify import Qualification, require_clean_exit


class Controls:
    def __init__(self, qualification: Qualification, records: list[dict]):
        self.qualification = qualification
        self.machine = qualification.machine
        self.output = qualification.output / "controls"
        self.passed = [record for record in records if record["result"] == "passed"]
        self.results: list[dict] = []

    def run(self) -> list[dict]:
        self._expect("completed_operation", None, self._completed_operation)
        self._expect("corrupt_expected_output", "status", self._corrupt_expected_output)
        self._expect("dangling_reference", "status", self._dangling_reference)
        self._expect("missing_event", "ended before", self._missing_event)
        self._expect("wrong_filesystem", "filesystem type", self._wrong_filesystem)
        self._expect("mismatched_uuid", "filesystem UUID", self._mismatched_uuid)
        self._expect("zero_selected_tests", "never reported", self._zero_selected_tests)
        self._expect("early_exit", "ended before", self._early_exit)
        self._expect("reused_boot_id", "new boot", self._reused_boot_id)
        self._expect("absent_case_record", "missing", self._absent_case_record)
        return self.results

    def _expect(self, name: str, reason: str | None, control: Callable[[Path], None]) -> None:
        directory = self.output / name
        directory.mkdir(parents=True)
        try:
            control(directory)
            observed = None
        except GuestFailure as exc:
            observed = str(exc)
        passed = observed is None if reason is None else observed is not None and reason in observed
        self.results.append(
            {"name": name, "expected_rejection": reason, "observed": observed, "passed": passed}
        )

    def _boot(self, directory: Path, mode: str, case_id: str, **options):
        image = images.copy(self.qualification.baseline, directory / "control.img")
        try:
            return self.machine.boot(image, mode, case_id, directory, **options)
        finally:
            image.unlink()

    def _completed_operation(self, directory: Path) -> None:
        self.image, self.expected = self.qualification.complete_operation(directory)
        self._verify_completed(directory, self._files())

    def _files(self) -> dict[str, bytes]:
        return {"fixtures/expected.json": json.dumps(self.expected).encode()}

    def _verify_completed(self, directory: Path, files: dict[str, bytes], source=None) -> None:
        image = images.copy(source or self.image, directory / "verify.img")
        try:
            boot = self.machine.boot(image, "verify", COMPLETED.id, directory, files=files)
        finally:
            image.unlink()
        require_clean_exit(boot)
        boot.require("retried")

    def _corrupt_expected_output(self, directory: Path) -> None:
        corrupt = b"incorrect expected contents\n"
        self._verify_completed(directory, {**self._files(), "fixtures/data.bin": corrupt})

    def _dangling_reference(self, directory: Path) -> None:
        damaged = images.copy(self.image, directory / "damaged.img")
        boot = self.machine.boot(damaged, "damage", COMPLETED.id, directory)
        require_clean_exit(boot)
        boot.require("damaged")
        self._verify_completed(directory, self._files(), damaged)

    def _missing_event(self, directory: Path) -> None:
        self._boot(directory, "exercise", MISSING_EVENT.id, stop_at=MISSING_EVENT.checkpoint)

    def _wrong_filesystem(self, directory: Path) -> None:
        other = next(name for name in FILESYSTEMS if name != self.machine.filesystem)
        self._boot(directory, "exercise", "C14", filesystem=other)

    def _mismatched_uuid(self, directory: Path) -> None:
        self._boot(directory, "exercise", "C14", identity=str(uuid.uuid4()))

    def _zero_selected_tests(self, directory: Path) -> None:
        self._boot(directory, "exercise", "C14", test="no::such::test").require("start")

    def _early_exit(self, directory: Path) -> None:
        self._boot(directory, "poweroff", "C14", stop_at="commit_returned")

    def _sample(self) -> dict:
        if not self.passed:
            raise GuestFailure("no passing record is available for this control")
        return dict(self.passed[0])

    def _reused_boot_id(self, _: Path) -> None:
        record = self._sample()
        record["recovery_boot_id"] = record["exercise_boot_id"]
        _reject(judge(record, self.qualification.environment))

    def _absent_case_record(self, _: Path) -> None:
        self._sample()
        expected = [(record["case_id"], record["repetition"]) for record in self.passed]
        _reject(verify.coverage(self.machine.filesystem, expected, self.passed[1:]))


def _reject(problems: list[str]) -> None:
    if problems:
        raise GuestFailure("; ".join(problems))
