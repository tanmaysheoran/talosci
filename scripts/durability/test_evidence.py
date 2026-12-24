import json
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory

import verify
from cases import (
    CASES,
    CONTROLS,
    FILESYSTEMS,
    REPLAY_CASES,
    TRACKING_REF,
    allowed_tips,
    candidate_tip,
    expected_cases,
    judge,
    old_tip,
    shard_of,
)
from qualify import recovery_observations

OLD, NEW = "a" * 64, "b" * 64


def environment(filesystem):
    return {
        "revision": "c" * 40, "modified": False, "source_digest": "source",
        "test_binary_digest": "binary", "guest_kernel": "6.12", "fixture_seed": 1,
        "kernel_digest": "kernel", "initramfs_digest": "initramfs",
        "run_id": f"run-{filesystem}", "filesystem": filesystem,
        "filesystem_uuid": f"uuid-{filesystem}", "qemu_version": "qemu", "accelerator": "tcg",
        "cache_mode": "none", "elapsed_seconds": 1.0,
    }


def record(filesystem, case_id, repetition):
    case = CASES[case_id]
    allowed = allowed_tips(case, OLD, NEW)
    boot = f"{filesystem}-{case_id}-{repetition}"
    shared = {key: value for key, value in environment(filesystem).items()
              if key not in {"modified", "elapsed_seconds", "test_binary_digest"}}
    return {
        **shared, "schema_version": 1, "case_id": case_id, "repetition": repetition,
        "mount_options": ["rw"], "checkpoint": case.checkpoint, "checkpoint_observed": True,
        "guest_killed_by_controller": True, "exercise_boot_id": f"{boot}-a",
        "recovery_boot_id": f"{boot}-b", "stopped_image_digest": boot,
        "recovery_image_digest": boot, "acknowledged": case.acknowledged, "old_tip": OLD,
        "candidate_tip": NEW, "allowed_tips": allowed, "recovered_tip": allowed[-1],
        "sqlite_check": "ok", "required_missing": [], "unexpected_integrity_errors": [],
        "expected_deferred": [], "actual_deferred": [], "verified_files": 1, "verified_bytes": 1,
        "retried": case_id in REPLAY_CASES, "problems": [], "result": "passed",
        "retry": {"repeated": case_id in REPLAY_CASES, "collected": case.repository == "work",
                  "cleared_locks": 0},
    }


def write_run(root, filesystem, selected=None):
    run = root / filesystem
    manifest = {"ahead": {"work": {"state": {"tip": NEW, "refs": {TRACKING_REF: OLD}}}}}
    for case_id, repetition in expected_cases(filesystem, selected):
        case = CASES[case_id]
        directory = run / "cases" / f"{case_id}-{repetition}"
        directory.mkdir(parents=True)
        entry = record(filesystem, case_id, repetition)
        state = {
            "tip": NEW if case.site in {"ahead", "rewritten"} else OLD,
            "refs": {TRACKING_REF: OLD},
        }
        manifest.setdefault(case.site, {}).setdefault(
            case.repository, {"state": state, "source_tip": NEW},
        )
        checkpoint = {"checkpoint": case.checkpoint, "trail": ["cut"], "output": {"candidate": NEW}}
        old, new = old_tip(case, state), candidate_tip(case, manifest, checkpoint)
        allowed = allowed_tips(case, old, new)
        entry.update(old_tip=old, candidate_tip=new, allowed_tips=allowed, checkpoint_trail=["cut"])
        raw = {"raw": {"quick_check": "ok", "integrity_check": "ok"}, "leftovers": []}
        integrity = {
            "stale_locks": [], "required_missing": [], "expected_deferred": [],
            "report": {"deferred": []}, "unexpected": [], "orphan_explanations": [],
        }
        verified = {"recovered_tip": allowed[-1], "verified_files": 1, "verified_bytes": 1}
        retried = entry["retry"]
        entry.update(recovery_observations(raw, integrity, verified, retried))
        logs = {
            "exercise": [
                {"event": "start", "site": case.site, "repository": case.repository, "state": state},
            ],
            "verify": [
                {"event": "inspected", **raw}, {"event": "integrity", **integrity},
                {"event": "verified", **verified},
            ],
        }
        if case.id == "C04":
            logs["exercise"].append({"event": "generated", "text": "sibling"})
        if case.fresh_shard is not None:
            logs["exercise"].append({"event": "payload", "fresh_shard": case.fresh_shard})
            if not case.acknowledged:
                logs["verify"].extend(logs["exercise"][1:])
        logs["exercise"].append({"event": "checkpoint", **checkpoint})
        logs["verify"].extend([
            {"event": "retried", **retried}, {"event": "finished", "status": 0},
            {"event": "unmounted"},
        ])
        (directory / "record.json").write_text(json.dumps(entry))
        for name, log in logs.items():
            boot_id = entry[f"{'exercise' if name == 'exercise' else 'recovery'}_boot_id"]
            mounted = {"event": "mounted", "source": "/dev/vda", "filesystem": filesystem,
                       "uuid": entry["filesystem_uuid"], "options": "rw"}
            boot = {"event": "boot", "mode": name, "boot_id": boot_id, "kernel": entry["guest_kernel"]}
            lines = "".join(json.dumps({**event, "nonce": boot_id, "case_id": case_id}) + "\n"
                            for event in [boot, mounted, *log])
            (directory / f"{name}-events.jsonl").write_text(lines)
    controls = [{"name": name, "passed": True, "observed": None} for name in CONTROLS]
    (run / "controls.json").write_text(json.dumps(controls))
    (run / "environment.json").write_text(json.dumps(environment(filesystem)))
    (run / "baseline").mkdir()
    (run / "baseline/manifest.json").write_text(json.dumps(manifest))


class Evidence(unittest.TestCase):
    def setUp(self):
        temporary = TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        for filesystem in FILESYSTEMS:
            write_run(self.root, filesystem)

    def edit(self, name, **fields):
        path = self.root / name
        path.write_text(json.dumps({**json.loads(path.read_text()), **fields}))

    def assert_rejected(self, reason, **options):
        report = verify.inspect(self.root, **options)
        self.assertEqual(report["gate"], "failed")
        self.assertIn(reason, "\n".join(report["problems"]))

    def test_complete_evidence_passes(self):
        report = verify.inspect(self.root, revision="c" * 40)
        self.assertEqual(report["problems"], [])
        self.assertEqual(report["gate"], "passed")
        self.assertEqual({name: item["passed"] for name, item in report["filesystems"].items()},
                         {"ext4": 44, "xfs": 44})

    def test_missing_evidence_is_rejected(self):
        with TemporaryDirectory() as empty:
            report = verify.inspect(Path(empty))
        self.assertEqual(report["gate"], "failed")
        self.assertIn("ext4: case C01 repetition 1 is missing", report["problems"])
        self.assertIn("xfs: case C01 repetition 1 is missing", report["problems"])

    def test_missing_repetition_is_rejected(self):
        (self.root / "ext4/cases/C13-2/record.json").unlink()
        self.assert_rejected("ext4: case C13 repetition 2 is missing")

    def test_duplicate_case_is_rejected(self):
        self.edit("xfs/cases/C13-2/record.json", repetition=1)
        self.assert_rejected("xfs: case C13 repetition 1 is duplicated")

    def test_missing_control_is_rejected(self):
        path = self.root / "ext4/controls.json"
        path.write_text(json.dumps(json.loads(path.read_text())[1:]))
        self.assert_rejected("ext4: control completed_operation did not pass")

    def test_mixed_revisions_are_rejected(self):
        self.edit("xfs/environment.json", revision="d" * 40)
        self.assert_rejected("the runs do not share one revision")

    def test_stale_revision_is_rejected(self):
        self.assert_rejected("not for revision", revision="d" * 40)

    def test_uncommitted_sources_need_an_explicit_choice(self):
        for filesystem in FILESYSTEMS:
            self.edit(f"{filesystem}/environment.json", modified=True)
        self.assert_rejected("uncommitted sources")
        report = verify.inspect(self.root, allow_modified=True)
        self.assertEqual((report["gate"], report["source"]["modified"]), ("passed", True))
        self.assertEqual(report["qualification"], "diagnostic")

    def test_boot_reuse_across_cases_is_rejected(self):
        reused = record("ext4", "C01", 1)["recovery_boot_id"]
        self.edit("ext4/cases/C02-1/record.json", recovery_boot_id=reused)
        self.assert_rejected("was used more than once")

    def test_log_without_the_checkpoint_is_rejected(self):
        log = self.root / "ext4/cases/C09-1/exercise-events.jsonl"
        log.write_text(log.read_text().splitlines()[0] + "\n")
        self.assert_rejected("does not contain the expected ordered events")

    def test_failed_record_is_rejected(self):
        self.edit("ext4/cases/C09-1/record.json", result="pending")
        self.assert_rejected("the case did not pass")

    def test_mixed_guest_artifacts_are_rejected(self):
        self.edit("xfs/environment.json", initramfs_digest="other initramfs", kernel_digest="other kernel")
        report = verify.inspect(self.root)
        self.assertIn("the runs do not share one initramfs_digest", report["problems"])
        self.assertIn("the runs do not share one kernel_digest", report["problems"])

    def test_event_logs_must_match_the_case_boot_mount_and_result(self):
        log = self.root / "ext4/cases/C14-1/verify-events.jsonl"
        original = log.read_text()
        for event_name, changes, reason in (
            ("boot", {"case_id": "C01"}, "log names another case"),
            ("boot", {"mode": "prepare"}, "boot does not match"),
            ("boot", {"kernel": "other"}, "boot does not match"),
            ("mounted", {"filesystem": "xfs"}, "mount does not match"),
            ("mounted", {"uuid": "other"}, "mount does not match"),
            ("mounted", {"source": "tmpfs"}, "mount does not match"),
            ("mounted", {"options": "ro"}, "mount does not match"),
            ("verified", {"verified_bytes": 2}, "do not match recorded verified_bytes"),
            ("integrity", {"required_missing": ["lost chunk"]}, "do not match recorded required_missing"),
        ):
            with self.subTest(event=event_name, changes=changes):
                entries = [json.loads(line) for line in original.splitlines()]
                next(event for event in entries if event["event"] == event_name).update(changes)
                log.write_text("".join(json.dumps(event) + "\n" for event in entries))
                self.assert_rejected(reason)

    def test_reused_nonce_is_rejected_even_with_distinct_boot_ids(self):
        path = self.root / "ext4/cases/C14-1"
        nonce = verify.events(path / "exercise-events.jsonl")[0]["nonce"]
        log = path / "verify-events.jsonl"
        entries = verify.events(log)
        log.write_text("".join(json.dumps({**entry, "nonce": nonce}) + "\n" for entry in entries))
        self.assert_rejected("boot nonce")

    def test_publication_must_return_the_prepared_revision(self):
        path = self.root / "ext4/cases/C33-1/exercise-events.jsonl"
        log = verify.events(path)
        log[-1]["output"]["candidate"] = OLD
        path.write_text("".join(json.dumps(event) + "\n" for event in log))
        self.assert_rejected("intended source tip")

    def test_publication_cannot_choose_its_own_expected_revision(self):
        manifest = self.root / "ext4/baseline/manifest.json"
        data = json.loads(manifest.read_text())
        data["ahead"]["work"]["state"]["tip"] = OLD
        manifest.write_text(json.dumps(data))
        self.assert_rejected("ext4: C33-1: the recorded tips do not match")

    def test_record_cannot_replace_the_intended_fetch_tip(self):
        self.edit("ext4/cases/C22-1/record.json", candidate_tip=OLD, recovered_tip=OLD,
                  allowed_tips=[OLD])
        self.assert_rejected("recorded tips do not match")

    def test_diagnostic_subset_requires_exact_coverage(self):
        self.assert_rejected("case C01 repetition 1 is not in the manifest", selected_cases=["C14"])
        with TemporaryDirectory() as temporary:
            root = Path(temporary)
            for filesystem in FILESYSTEMS:
                write_run(root, filesystem, ["C14"])
            report = verify.inspect(root, selected_cases=["C14"])
            self.assertEqual(report["gate"], "passed", report["problems"])
            self.assertEqual(report["qualification"], "diagnostic")
            (root / "xfs/cases/C14-2/record.json").unlink()
            report = verify.inspect(root, selected_cases=["C14"])
            self.assertIn("xfs: case C14 repetition 2 is missing", report["problems"])
            for filesystem in FILESYSTEMS:
                for path in (root / filesystem).glob("cases/*/record.json"):
                    path.unlink()
            report = verify.inspect(root, selected_cases=["C14"])
            self.assertEqual(report["gate"], "failed")
            self.assertIn("ext4: case C14 repetition 1 is missing", report["problems"])


class Judgement(unittest.TestCase):
    def test_each_changed_observation_is_rejected(self):
        changes = {
            "schema_version": 2, "revision": "other", "filesystem": "xfs",
            "filesystem_uuid": "other", "cache_mode": "unsafe", "mount_options": [],
            "checkpoint": "other", "checkpoint_observed": False,
            "guest_killed_by_controller": False, "recovery_boot_id": "ext4-C13-1-a",
            "recovery_image_digest": "other", "acknowledged": True, "allowed_tips": [OLD, NEW],
            "recovered_tip": OLD, "candidate_tip": None, "sqlite_check": "failed",
            "required_missing": ["chunk"], "unexpected_integrity_errors": ["error"],
            "actual_deferred": ["chunk"], "verified_files": 0, "verified_bytes": 0,
            "retried": True, "case_id": "C99",
        }
        good = record("ext4", "C13", 1)
        self.assertEqual(judge(good, environment("ext4")), [])
        for field, value in changes.items():
            with self.subTest(field):
                self.assertTrue(judge({**good, field: value}, environment("ext4")))
                missing = {key: item for key, item in good.items() if key != field}
                self.assertTrue(judge(missing, environment("ext4")))

    def test_replay_and_collection_are_independent(self):
        for case, repeated, collected in (
            ("C30", True, True), ("C33", False, True), ("C34", False, False)
        ):
            with self.subTest(case):
                entry = record("ext4", case, 1)
                self.assertIs(entry["retried"], repeated)
                self.assertIs(entry["retry"]["collected"], collected)
                self.assertEqual(judge(entry, environment("ext4")), [])
                for key in ("repeated", "collected"):
                    retry = dict(entry["retry"])
                    retry[key] = not retry[key]
                    changed = {**entry, "retried": retry["repeated"], "retry": retry}
                    self.assertTrue(judge(changed, environment("ext4")))

    def test_only_an_unfinished_ref_change_allows_both_tips(self):
        ambiguous = [case.id for case in CASES.values() if case.tips == "either"]
        self.assertEqual(ambiguous, ["C18"])

    def test_matrix_has_the_required_interruptions(self):
        for filesystem in FILESYSTEMS:
            cases = expected_cases(filesystem)
            self.assertEqual((len(cases), len({case for case, _ in cases})), (44, 34))
            shards = [shard_of(cases, index, 2) for index in range(2)]
            self.assertEqual(sorted(shards[0] + shards[1]), cases)
        for invalid in (lambda: expected_cases("tmpfs"), lambda: expected_cases("ext4", ["C99"])):
            self.assertRaises(ValueError, invalid)


if __name__ == "__main__":
    unittest.main()
