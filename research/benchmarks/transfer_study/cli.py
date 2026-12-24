from __future__ import annotations

import argparse
import json
import re
import sys
from pathlib import Path

from .corpus import guard, load_pins, load_prepared, prepare
from .custody import (
    SOURCE_TREE,
    StudyError,
    load_run,
    plain_path,
    read_regular,
    separate_roots,
    write_json_once,
)
from .fixtures import FIXTURES

COMPLETE, FAILED, REFUSED, BLOCKED = 0, 1, 2, 3
SECRET = re.compile(r"(?i)bearer [a-z0-9._~+/-]{8,}|basic [a-z0-9+/=]{12,}|://[^/\s:@]+:[^@\s/]+@")


def _parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        prog="transfer_study", description="Measure Talos, Git LFS and Git transfer workflows."
    )
    actions = parser.add_subparsers(dest="action", required=True)

    make = actions.add_parser("prepare", help="build immutable, verified inputs")
    make.add_argument("name", choices=(*FIXTURES, *load_pins()))
    make.add_argument("--inputs", type=Path, required=True, help="private input root")
    make.add_argument("--corpus", type=Path, help="read-only corpus directory for pinned datasets")

    go = actions.add_parser("run", help="execute the planned units and seal the evidence")
    go.add_argument("--prepared", type=Path, required=True, help="directory printed by prepare")
    go.add_argument("--work", type=Path, required=True, help="disposable workspace root")
    go.add_argument("--results", type=Path, required=True, help="immutable results root")
    go.add_argument(
        "--arm",
        action="append",
        required=True,
        metavar="NAME=SYSTEM[:EXECUTABLE]",
        help="for example base=talos:/env/bin/talos, lfs=git-lfs or git=git; repeatable",
    )
    go.add_argument("--transport", action="append", choices=("fs", "http"))
    go.add_argument("--units", action="append", choices=("workflow", "startup", "locks"))
    go.add_argument("--trials", type=int, default=1)
    go.add_argument("--seed", type=int, default=20261223)
    go.add_argument("--session", default="session-1", help="label for this measurement session")
    go.add_argument("--cache", choices=("evicted", "warm"), default="evicted")
    go.add_argument("--timeout", type=float, default=6 * 3600, help="seconds for each command")
    go.add_argument(
        "--wire",
        choices=("relay", "direct"),
        default="relay",
        help="count bytes and connections through a loopback relay, or skip those counters",
    )
    go.add_argument("--protect", type=Path, action="append", help="extra path no root may overlap")
    go.add_argument("--resume", metavar="RUN_ID", help="finish units that never started")

    reduce = actions.add_parser("summarize", help="reduce sealed runs or the historical result")
    reduce.add_argument("runs", type=Path, nargs="*")
    reduce.add_argument("--historical", type=Path, help="replay the pinned git-lfs.json")
    reduce.add_argument("--output", type=Path, required=True, help="new file to create")

    check = actions.add_parser("verify", help="check custody, evidence and prepared inputs")
    check.add_argument("runs", type=Path, nargs="*")
    check.add_argument("--prepared", type=Path, help="also hash this prepared input directory")
    check.add_argument("--unsealed", action="store_true", help="inspect an interrupted run")

    judge = actions.add_parser("compare", help="label each paired cell")
    judge.add_argument("runs", type=Path, nargs="+")
    judge.add_argument("--candidate", required=True)
    judge.add_argument("--baseline", required=True)
    judge.add_argument("--family", type=int, default=1, help="cells in a family-wide claim")
    judge.add_argument("--output", type=Path, required=True, help="new file to create")
    return parser


def _show(value) -> None:
    print(json.dumps(value, indent=1, sort_keys=True))


def _output(path: Path) -> Path:
    path = plain_path(path)
    separate_roots({"output": path}, {"source tree": SOURCE_TREE})
    if path.exists():
        raise StudyError(f"{path.name} already exists; choose a new output file")
    return path


def _prepare(options) -> int:
    protected = {"source tree": SOURCE_TREE}
    if options.corpus:
        protected["corpus"] = options.corpus
    separate_roots({"inputs": options.inputs}, protected)
    path = prepare(options.inputs, options.name, options.corpus)
    prepared = load_prepared(path)
    keys = ("name", "label", "license", "inputs_digest", "exclusions")
    revisions = [
        {"label": rev["label"], "files": len(rev["files"]), "bytes": rev["bytes"]}
        for rev in prepared["revisions"]
    ]
    shown = {key: prepared[key] for key in keys}
    _show({"prepared": str(path), **shown, "revisions": revisions})
    return COMPLETE


def _run(options) -> int:
    from .runner import run
    from .systems import parse_arm

    options.transport = options.transport or ["fs"]
    options.units = options.units or ["workflow"]
    directory, statuses = run(options, [parse_arm(text) for text in options.arm])
    _show({"run": str(directory), "units": statuses})
    found = set(statuses.values())
    if found == {"complete"}:
        return COMPLETE
    return BLOCKED if "blocked" in found and found <= {"blocked", "complete"} else FAILED


def _summarize(options) -> int:
    from .historical import replay
    from .summary import summarize_runs

    if bool(options.runs) == bool(options.historical):
        raise StudyError("summarize takes run directories or --historical, not both")
    output = _output(options.output)
    if options.historical:
        result = replay(options.historical)
        write_json_once(output, result)
        _show({"headline": result["headline"], "mismatches": len(result["reconciliation"])})
        return FAILED if result["reconciliation"] else COMPLETE
    result = summarize_runs([load_run(path) for path in options.runs])
    write_json_once(output, result)
    totals, missing = result["totals"], result["missing_units"]
    incomplete = len(missing) + sum(unit["status"] != "complete" for unit in result["units"])
    _show({"totals": totals, "missing_units": missing, "incomplete_units": incomplete})
    return FAILED if totals["invalid"] or incomplete else COMPLETE


def _leaks(text: str) -> bool:
    return bool(SECRET.search(text)) or f"{Path.home()}/" in text


def exposed(records: list[dict]) -> list:
    return [record["seq"] for record in records if _leaks(json.dumps(record))]


def _verify(options) -> int:
    from .summary import summarize_runs

    if not options.runs and not options.prepared:
        raise StudyError("name a run directory or --prepared")
    report, sound = {"runs": []}, True
    if options.prepared:
        path = plain_path(options.prepared)
        report["prepared"] = guard(path, load_prepared(path))
    for path in options.runs:
        manifest, records = load_run(path, sealed=not options.unsealed)
        result = summarize_runs([(manifest, records)])
        unfinished = [unit for unit in result["units"] if unit["status"] != "complete"]
        leaks = exposed(records)
        for log in sorted(path.glob("*.log")):
            if _leaks(read_regular(log).decode(errors="replace")):
                leaks.append(log.name)
        invalid = [row for row in result["ops"] if row["invalid"]]
        recorded = manifest["plan"]["dataset"]["inputs_digest"]
        if options.prepared and report["prepared"]["inputs_digest"] != recorded:
            raise StudyError(f"{manifest['run_id']} used other prepared inputs")
        good = not (unfinished or leaks or invalid or result["missing_units"])
        sound = sound and good
        keys = ("dataset", "arm", "transport", "op", "revision", "invalid_reasons")
        report["runs"].append(
            {
                "run_id": manifest["run_id"],
                "ok": good,
                "totals": result["totals"],
                "unfinished_units": unfinished,
                "missing_units": result["missing_units"],
                "invalid": [{key: row.get(key) for key in keys} for row in invalid],
                "exposed_values": leaks,
            }
        )
    _show(report)
    return COMPLETE if sound else FAILED


def _compare(options) -> int:
    from .verdict import compare

    output = _output(options.output)
    runs = [load_run(path) for path in options.runs]
    result = compare(runs, options.candidate, options.baseline, options.family)
    write_json_once(output, result)
    labels = [cell["label"] for cell in result["cells"]]
    counts = {label: labels.count(label) for label in sorted(set(labels))}
    _show({"labels": counts, "incomplete_units": len(result["incomplete_units"])})
    return COMPLETE


def main(argv: list[str] | None = None) -> int:
    options = _parser().parse_args(argv)
    actions = {
        "prepare": _prepare,
        "run": _run,
        "summarize": _summarize,
        "verify": _verify,
        "compare": _compare,
    }
    try:
        return actions[options.action](options)
    except (StudyError, FileNotFoundError, PermissionError) as exc:
        print(f"transfer_study: {exc}", file=sys.stderr)
        return REFUSED
