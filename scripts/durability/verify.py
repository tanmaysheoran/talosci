#!/usr/bin/env python3
from __future__ import annotations

import argparse
import json
import sys
from collections import Counter
from pathlib import Path

from cases import CASES, CONTROLS, FILESYSTEMS, candidate_tip, expected_cases, judge, old_tip
from qualify import recovery_observations

COMMON = (
    "revision", "source_digest", "test_binary_digest", "guest_kernel", "kernel_digest",
    "initramfs_digest", "fixture_seed",
)


def coverage(filesystem: str, expected: list[tuple[str, int]], records: list[dict]) -> list[str]:
    counted = Counter((record.get("case_id"), record.get("repetition")) for record in records)
    problems = [
        f"{filesystem}: case {case} repetition {repetition} is missing"
        for case, repetition in expected
        if not counted[(case, repetition)]
    ]
    problems += [
        f"{filesystem}: case {case} repetition {repetition} is duplicated"
        for (case, repetition), count in counted.items()
        if count > 1
    ]
    problems += [
        f"{filesystem}: case {case} repetition {repetition} is not in the manifest"
        for case, repetition in counted
        if (case, repetition) not in expected
    ]
    return problems


def events(path: Path) -> list[dict]:
    return [json.loads(line) for line in path.read_text().splitlines()]


def cross_check(
    directory: Path, record: dict, environment: dict, manifest: dict, nonces: Counter[str]
) -> list[str]:
    try:
        case = CASES[record["case_id"]]
        exercise = events(directory / "exercise-events.jsonl")
        recovery = events(directory / "verify-events.jsonl")
        exercise_names = ["boot", "mounted", "start"]
        if case.id == "C04":
            exercise_names.append("generated")
        if case.fresh_shard is not None:
            exercise_names.append("payload")
        exercise_names.append("checkpoint")
        recovery_names = ["boot", "mounted", "inspected", "integrity", "verified"]
        if case.fresh_shard is not None and not case.acknowledged:
            recovery_names.extend(exercise_names[3:-1])
        recovery_names.extend(["retried", "finished", "unmounted"])
        problems = []
        for log, names, mode, field in (
            (exercise, exercise_names, "exercise", "exercise_boot_id"),
            (recovery, recovery_names, "verify", "recovery_boot_id"),
        ):
            if [event["event"] for event in log] != names:
                problems.append(f"the {mode} log does not contain the expected ordered events")
                continue
            boot, mount = log[:2]
            nonce = boot["nonce"]
            if not isinstance(nonce, str) or not nonce or any(event["nonce"] != nonce for event in log):
                problems.append(f"the {mode} event log does not identify a single boot nonce")
            else:
                nonces[nonce] += 1
            if any(event["case_id"] != case.id for event in log):
                problems.append(f"the {mode} log names another case")
            if (boot["mode"], boot["kernel"], boot["boot_id"]) != (
                mode, environment["guest_kernel"], record[field],
            ):
                problems.append(f"the {mode} boot does not match the case record and guest kernel")
            options = mount["options"].split(",")
            if (mount["source"], mount["filesystem"], mount["uuid"], options) != (
                "/dev/vda", environment["filesystem"], environment["filesystem_uuid"],
                record["mount_options"],
            ) or "rw" not in options:
                problems.append(f"the {mode} mount does not match the expected writable data disk")
        if problems:
            return problems
        start, checkpoint = exercise[2], exercise[-1]
        baseline = manifest[case.site][case.repository]
        if (start["site"], start["repository"], start["state"]) != (
            case.site, case.repository, baseline["state"],
        ):
            problems.append("the exercise start does not match the baseline")
        if case.fresh_shard is not None and exercise[-2]["fresh_shard"] is not case.fresh_shard:
            problems.append("the exercise did not use the intended shard")
        if (checkpoint["checkpoint"], checkpoint["trail"]) != (
            case.checkpoint, record["checkpoint_trail"],
        ):
            problems.append("the exercise checkpoint does not match the record")
        if (record["old_tip"], record["candidate_tip"]) != (
            old_tip(case, baseline["state"]), candidate_tip(case, manifest, checkpoint),
        ):
            problems.append("the recorded tips do not match the baseline and checkpoint")
        if (case.selected == "tracking" or case.id == "C33") and (
            checkpoint["output"]["candidate"] != candidate_tip(case, manifest, checkpoint)
        ):
            problems.append("the checkpoint does not match the intended source tip")
        if recovery[-2]["status"] != 0:
            problems.append("the recovery verifier did not finish successfully")
        observations = recovery_observations(*recovery[2:5], recovery[-3])
        for key, value in observations.items():
            if key not in record or record[key] != value:
                problems.append(f"the recovery events do not match recorded {key}")
        return problems
    except (OSError, ValueError, KeyError, TypeError, AttributeError) as exc:
        return [f"event evidence is incomplete or unreadable: {exc}"]


def load(run: Path) -> tuple[dict, list[tuple[Path, dict]], list[dict], dict]:
    environment = json.loads((run / "environment.json").read_text())
    records = [
        (path.parent, json.loads(path.read_text()))
        for path in sorted(run.glob("cases/*/record.json"))
    ]
    controls = run / "controls.json"
    manifest = json.loads((run / "baseline" / "manifest.json").read_text())
    return environment, records, json.loads(controls.read_text()) if controls.exists() else [], manifest


def inspect(
    root: Path, *, revision: str | None = None, allow_modified: bool = False,
    selected_cases: list[str] | None = None,
) -> dict:
    full = not selected_cases
    problems: list[str] = []
    found = {path.parent for path in root.rglob("environment.json")}
    runs = []
    for run in sorted(found):
        try:
            runs.append(load(run))
        except (OSError, ValueError) as exc:
            problems.append(f"{run.name}: evidence is unreadable: {exc}")
    if not runs:
        problems.append("no evidence was found")
    for name in COMMON:
        values = {str(environment.get(name)) for environment, _, _, _ in runs}
        if len(values) > 1 or "None" in values or "" in values:
            problems.append(f"the runs do not share one {name}")
    if revision and any(environment.get("revision") != revision for environment, _, _, _ in runs):
        problems.append(f"the evidence is not for revision {revision}")
    modified = any(environment.get("modified") is not False for environment, _, _, _ in runs)
    if modified and not allow_modified:
        problems.append("the evidence was produced from uncommitted sources")

    counts = {}
    boots: Counter[str] = Counter()
    nonces: Counter[str] = Counter()
    for filesystem in FILESYSTEMS:
        selected = [run for run in runs if run[0].get("filesystem") == filesystem]
        records = [record for _, entries, _, _ in selected for _, record in entries]
        problems += coverage(filesystem, expected_cases(filesystem, selected_cases), records)
        for environment, entries, _, manifest in selected:
            for directory, record in entries:
                label = f"{filesystem}: {directory.name}"
                failures = [
                    *judge(record, environment),
                    *cross_check(directory, record, environment, manifest, nonces),
                ]
                failures += record.get("problems", ["no recorded result"])
                if record.get("result") != "passed":
                    failures.append("the case did not pass")
                problems += [f"{label}: {failure}" for failure in dict.fromkeys(failures)]
                boots.update(
                    str(record.get(name)) for name in ("exercise_boot_id", "recovery_boot_id")
                )
        controls = [control for _, _, results, _ in selected for control in results]
        outcomes = Counter(control["name"] for control in controls if control["passed"] is True)
        problems += [
            f"{filesystem}: control {name} did not pass"
            for name in CONTROLS
            if full and not outcomes[name]
        ]
        problems += [
            f"{filesystem}: control {control['name']} failed: {control['observed']}"
            for control in controls
            if control["passed"] is not True
        ]
        counts[filesystem] = {
            "passed": sum(record.get("result") == "passed" for record in records),
            "failed": sum(record.get("result") != "passed" for record in records),
            "distinct_cases": len({record.get("case_id") for record in records}),
            "controls": len(controls),
            "verified_bytes": sum(record.get("verified_bytes", 0) for record in records),
            "elapsed_seconds": sum(item[0].get("elapsed_seconds", 0) for item in selected),
        }
    problems += [f"boot {boot} was used more than once" for boot, n in boots.items() if n > 1]
    problems += [f"boot nonce {nonce} was used more than once" for nonce, n in nonces.items() if n > 1]
    return {
        "gate": "failed" if problems else "passed",
        "qualification": "full" if full and not modified else "diagnostic",
        "complete_matrix_required": full,
        "source": {name: runs[0][0].get(name) for name in COMMON} | {"modified": modified}
        if runs else None,
        "filesystems": counts,
        "problems": problems,
    }


def main() -> int:
    parser = argparse.ArgumentParser(description="Verify crash qualification evidence.")
    parser.add_argument("--input", type=Path, required=True, help="directory with one or more runs")
    coverage_mode = parser.add_mutually_exclusive_group()
    coverage_mode.add_argument("--require-full", action="store_true",
                               help="require every case and control on both filesystems (default)")
    coverage_mode.add_argument("--case", action="append", choices=sorted(CASES),
                               help="require this diagnostic case on both filesystems")
    parser.add_argument("--revision", help="require evidence for this Git revision")
    parser.add_argument("--allow-modified", action="store_true",
                        help="accept evidence from uncommitted sources as diagnostic only")
    args = parser.parse_args()
    report = inspect(args.input, revision=args.revision, allow_modified=args.allow_modified,
                     selected_cases=args.case)
    print(json.dumps(report, indent=2))
    (args.input / "report.json").write_text(json.dumps(report, indent=2) + "\n")
    return int(report["gate"] != "passed")


if __name__ == "__main__":
    sys.exit(main())
