import json
import os
import subprocess
import sys
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest import mock

import archive
import build_guest
import changes
import fixtures
import images
import machine
import run as runner
from cases import CASES

GUEST = '''
import json, re, sys, time
arguments = sys.argv[1]
nonce = re.search("talos_nonce=(\\\\w+)", arguments)[1]
def emit(event, **fields):
    line = {"event": event, "nonce": nonce, "case_id": "C14", **fields}
    print("TALOS " + json.dumps(line), flush=True)
'''


class Handshake(unittest.TestCase):
    def setUp(self):
        temporary = TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.directory = Path(temporary.name)
        (self.directory / "initramfs.cpio").write_bytes(archive.pack([]))
        self.machine = machine.Machine(self.directory, "ext4", "identity")

    def boot(self, script, **options):
        def command(_kernel, _initrd, _image, _console, arguments):
            return [sys.executable, "-c", GUEST + script, arguments]

        with mock.patch.object(machine, "command", command):
            return self.machine.boot(
                self.directory / "disk", "exercise", "C14", self.directory, **options
            )

    def assert_failure(self, reason, script, **options):
        with self.assertRaisesRegex(machine.GuestFailure, reason):
            self.boot(script, **options)

    def test_guest_is_killed_at_the_checkpoint(self):
        boot = self.boot(
            'emit("start"); emit("checkpoint", checkpoint="cut"); time.sleep(60)', stop_at="cut"
        )
        self.assertTrue(boot.killed)
        self.assertEqual(boot.returncode, -9)
        log = (self.directory / "exercise-events.jsonl").read_text().splitlines()
        self.assertEqual([json.loads(line)["event"] for line in log], ["start", "checkpoint"])

    def test_completion_without_a_checkpoint_is_rejected(self):
        self.assert_failure("ended before 'cut'", 'emit("completed")', stop_at="cut")

    def test_other_checkpoint_is_rejected(self):
        script = 'emit("checkpoint", checkpoint="other"); time.sleep(60)'
        self.assert_failure("unexpected checkpoint", script, stop_at="cut")

    def test_events_after_the_checkpoint_are_rejected(self):
        script = '''
line = {"nonce": nonce, "case_id": "C14", "checkpoint": "cut"}
events = [json.dumps({"event": name, **line}) for name in ("checkpoint", "completed")]
print("\\n".join(f"TALOS {event}" for event in events), flush=True)
time.sleep(60)
'''
        self.assert_failure("'completed' followed the checkpoint", script, stop_at="cut")

    def test_foreign_and_malformed_events_are_rejected(self):
        self.assert_failure("nonce", 'nonce = "other"; emit("start")')
        self.assert_failure("another case", 'emit("start", case_id="C01")')
        self.assert_failure("malformed", 'print("TALOS {")')
        self.assert_failure("inside an event", 'print("TALOS {", end="")')

    def test_refusal_is_reported(self):
        self.assert_failure("wrong disk", 'emit("refused", reason="wrong disk"); time.sleep(60)')

    def test_silent_guest_times_out(self):
        with mock.patch.object(machine, "BOOT_SECONDS", 0.2):
            self.assert_failure("timed out during boot", "time.sleep(60)")

    def test_zero_selected_tests_have_no_start_event(self):
        boot = self.boot('emit("boot"); emit("finished", status=0)')
        self.assertRaisesRegex(machine.GuestFailure, "never reported 'start'", boot.require, "start")

    def test_requests_are_validated(self):
        for mode, case_id in (("shell", "C14"), ("exercise", "C14 init=/bin/sh")):
            with self.assertRaises(machine.GuestFailure):
                self.machine.boot(self.directory / "disk", mode, case_id, self.directory)


class Images(unittest.TestCase):
    def setUp(self):
        temporary = TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.directory = Path(temporary.name)

    def test_only_new_private_files_are_formatted(self):
        existing = self.directory / "existing"
        existing.write_bytes(b"keep")
        alias = self.directory / "alias"
        alias.symlink_to(existing)
        with mock.patch.object(images.subprocess, "run") as run:
            for path in (existing, alias, Path("/dev/null")):
                self.assertRaises(OSError, images.create, path, "ext4")
            self.assertRaises(images.ImageError, images.create, self.directory / "new", "btrfs")
            run.assert_not_called()
        self.assertEqual(existing.read_bytes(), b"keep")

    def test_digest_ignores_allocation_and_detects_changes(self):
        sparse, written = self.directory / "sparse", self.directory / "written"
        payload = b"x" * 5000
        with sparse.open("wb") as file:
            file.truncate(4 * images.BLOCK)
            file.seek(images.BLOCK + 10)
            file.write(payload)
        content = bytearray(4 * images.BLOCK)
        content[images.BLOCK + 10:images.BLOCK + 10 + len(payload)] = payload
        written.write_bytes(content)
        self.assertEqual(images.digest(sparse), images.digest(written))
        copied = images.copy(sparse, self.directory / "copied")
        self.assertEqual(images.digest(sparse), images.digest(copied))
        with copied.open("r+b") as file:
            file.seek(3 * images.BLOCK)
            file.write(b"y")
        self.assertNotEqual(images.digest(sparse), images.digest(copied))


class Guest(unittest.TestCase):
    def test_binary_comes_from_the_cargo_message(self):
        def message(executable, kind="lib", test=True):
            return json.dumps({
                "reason": "compiler-artifact", "executable": executable,
                "target": {"name": "talos_core", "kind": [kind]}, "profile": {"test": test},
            })

        with mock.patch.object(build_guest, "output", return_value=f"{build_guest.TEST_NAME}: test\n"):
            found = build_guest.test_binary("\n".join(
                [message(None), message("/library", test=False), message("/unit")]
            ))
            self.assertEqual(found, Path("/unit"))
            for messages in ("", message("/a") + "\n" + message("/b")):
                self.assertRaises(build_guest.PrerequisiteError, build_guest.test_binary, messages)
        with mock.patch.object(build_guest, "output", return_value="0 tests, 0 benchmarks\n"):
            self.assertRaises(
                build_guest.PrerequisiteError, build_guest.test_binary, message("/unit")
            )

    def test_fixtures_are_stable(self):
        total = build_guest.digest(b"".join(
            name.encode() + data for name, data in sorted(fixtures.build().items())
        ))
        self.assertEqual(total, "c5995e0eb1981668c262d58c47e7a447621cb1840e274972748fcf96357fb522")

    def test_boot_files_must_match_the_manifest(self):
        with TemporaryDirectory() as temporary:
            directory = Path(temporary)
            expected = {"vmlinuz": "kernel_digest", "initramfs.cpio": "initramfs_digest"}
            for name in expected:
                (directory / name).write_text(name)
            manifest = {field: build_guest.digest(name.encode()) for name, field in expected.items()}
            runner.validate_boot_files(directory, manifest)
            for name, field in expected.items():
                with self.subTest(name=name):
                    path = directory / name
                    path.write_text("wrong boot file")
                    with self.assertRaisesRegex(machine.GuestFailure, field):
                        runner.validate_boot_files(directory, manifest)
                    path.write_text(name)

    def test_guest_scenarios_match_the_case_table(self):
        source = (build_guest.ROOT / "crates/talos-core/src/repo/tests/durability_guest"
                  / "scenarios.rs").read_text()
        for case in CASES.values():
            self.assertIn(f'"{case.id}" =>', source)
            self.assertIn(f'"{case.checkpoint}"', source)


class Changes(unittest.TestCase):
    def setUp(self):
        temporary = TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.addCleanup(os.chdir, os.getcwd())
        os.chdir(temporary.name)
        self.git("init", "-q", "-b", "main")
        self.base = self.commit("README.md", "crates/talos-core/src/cas/store.rs", "docs/a.md")

    def git(self, *arguments):
        identity = ["-c", "user.name=Test", "-c", "user.email=test@example.invalid"]
        return subprocess.run(["git", *identity, *arguments], check=True, capture_output=True,
                              text=True).stdout.strip()

    def commit(self, *paths):
        for path in paths:
            Path(path).parent.mkdir(parents=True, exist_ok=True)
            Path(path).write_text(f"{path}\n" * 20)
        self.git("add", "--all")
        self.git("commit", "-q", "-m", "change")
        return self.git("rev-parse", "HEAD")

    def test_storage_paths_require_the_matrix(self):
        for path in ("crates/talos-core/src/repo/new.rs", "python/talos_ci/vcs.py", "Cargo.lock",
                     "python/talos_ci/server/sync.py", "enhancement plans/2.md",
                     "scripts/durability/run.py", ".github/workflows/cas-durability.yml"):
            self.assertTrue(changes.affects_storage(path), path)
        for path in ("README.md", "web/src/app.ts", "python/talos_ci/report/html.py"):
            self.assertFalse(changes.affects_storage(path), path)

    def test_documentation_change_does_not(self):
        self.assertFalse(changes.classify(self.base, self.commit("docs/b.md"))[0])

    def test_moving_a_storage_file_away_requires_the_matrix(self):
        self.git("mv", "crates/talos-core/src/cas/store.rs", "docs/store.rs")
        self.assertTrue(changes.classify(self.base, self.commit("docs/a.md"))[0])

    def test_pull_request_is_compared_from_its_merge_base(self):
        self.git("checkout", "-q", "-b", "topic")
        topic = self.commit("docs/topic.md")
        self.git("checkout", "-q", "main")
        main = self.commit("crates/other.rs")
        self.assertFalse(changes.classify(main, topic)[0])
        self.assertTrue(changes.classify(main, topic, direct=True)[0])

    def test_incomplete_comparison_requires_the_matrix(self):
        for base, head in (("", self.base), ("0" * 40, self.base), ("f" * 40, self.base),
                           (self.base, self.base)):
            self.assertTrue(changes.classify(base, head)[0])


if __name__ == "__main__":
    unittest.main()
