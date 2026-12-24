from __future__ import annotations

import json
import math
from collections import Counter, defaultdict
from pathlib import Path

from .custody import StudyError, file_sha256
from .summary import METRICS, RESTORING, SCHEMA, outcome_reasons, summarize_ops

SOURCE_SCHEMA = "talosci-git-lfs-results/1"
EXCLUDED = ("ingest.", "startup.", "lock.")
DIRECT = ("wall_s", "user_s", "sys_s", "cpu_s", "max_rss_bytes", "read_bytes", "write_bytes")
SERVER = {
    "upload_bytes": "rx_bytes",
    "download_bytes": "tx_bytes",
    "server_cpu_s": "cpu_s",
    "server_peak_rss_bytes": "peak_memory_bytes",
}


def convert(record: dict) -> dict:
    keys = ("dataset", "system", "trial", "transport", "op", "revision", "execution")
    row = {**{key: record.get(key) for key in keys}, "arm": record["system"], "contract": None}
    if "skipped" in record:
        return {**row, "skipped": record["skipped"], "capability": None}
    server = next(iter((record.get("server") or {}).values()), {})
    row.update(
        ok=record["ok"],
        category="ok" if record["ok"] else "nonzero",
        error=record.get("error"),
        verified=record.get("verified"),
        wall_s=record.get("wall_s"),
        metrics={
            **dict.fromkeys(METRICS),
            **{key: record.get(key) for key in DIRECT},
            "requests": record.get("requests"),
            **{name: server.get(source) for name, source in SERVER.items()},
        },
    )
    row["invalid"] = outcome_reasons(row)
    return row


def flag_duplicates(rows: list[dict]) -> None:
    attempts = defaultdict(set)
    for row in rows:
        attempts[row["dataset"], row["system"], row["trial"]].add(row["execution"])
    repeated = Counter(_attempt(row) for row in rows)
    for row in rows:
        several = len(attempts[row["dataset"], row["system"], row["trial"]]) > 1
        sampled = row["op"].startswith("startup.")
        if several or (repeated[_attempt(row)] > 1 and not sampled):
            row.setdefault("invalid", []).append("duplicate_attempt")


def _attempt(row: dict) -> tuple:
    keys = ("dataset", "system", "trial", "transport", "op", "revision")
    return tuple(row[key] for key in keys)


def timed_pairs(rows: list[dict], candidate: str = "talos", baseline: str = "git-lfs") -> list:
    cells = defaultdict(dict)
    for row in rows:
        if row["metrics"]["wall_s"] and not row["op"].startswith(EXCLUDED):
            key = (row["dataset"], row["transport"], row["op"], row["revision"])
            cells[key][row["system"]] = row["metrics"]["wall_s"]["median"]
    return [
        {
            **dict(zip(("dataset", "transport", "op", "revision"), key, strict=True)),
            "candidate_s": sides[candidate],
            "baseline_s": sides[baseline],
            "factor": sides[candidate] / sides[baseline],
        }
        for key, sides in sorted(cells.items(), key=lambda item: str(item[0]))
        if candidate in sides and baseline in sides
    ]


def reconcile(rows: list[dict], published: list[dict]) -> list[dict]:
    names = ("dataset", "system", "transport", "op", "revision")
    recorded = {tuple(row[key] for key in names): row for row in published}
    replayed = {tuple(row[key] for key in names): row for row in rows}
    problems = [
        {"row": list(key), "problem": "present on one side only"}
        for key in sorted(recorded.keys() ^ replayed.keys(), key=str)
    ]
    for key in sorted(recorded.keys() & replayed.keys(), key=str):
        old, new = recorded[key], replayed[key]
        if "skipped" in old and not isinstance(old["skipped"], int):
            if new["skipped"] != old["trials"] or new["attempted"]:
                problems.append({"row": list(key), "problem": "skip mismatch"})
            continue
        counts = (old["ok"], old["failed"], old["verified"])
        if counts != (new["valid"], new["invalid"], new["verified"]):
            problems.append({"row": list(key), "problem": "attempt counts differ"})
        for metric in ("wall_s", "requests", "upload_bytes", "download_bytes"):
            before, after = old.get(metric), new["metrics"][metric]
            if (before is None) != (after is None) or (
                before and not math.isclose(before["median"], after["median"], rel_tol=1e-9)
            ):
                problems.append({"row": list(key), "problem": f"{metric} median differs"})
    return problems


def replay(path: Path) -> dict:
    source = json.loads(path.read_text())
    if source.get("schema") != SOURCE_SCHEMA:
        raise StudyError("this is not the pinned historical Git LFS result")
    converted = [convert(record) for record in source["records"]]
    flag_duplicates(converted)
    rows = summarize_ops(converted)
    pairs = timed_pairs(rows)
    restores = [
        row for row in converted if "skipped" not in row and row["op"].startswith(RESTORING)
    ]
    verified = Counter(row["system"] for row in restores if not row["invalid"])
    return {
        "schema": SCHEMA,
        "evidence": "historical",
        "usable_as_contender": False,
        "source": {
            "sha256": file_sha256(path),
            "tools": source["environment"]["tools"],
            "host": source["environment"]["host"],
        },
        "reconciliation": reconcile(rows, source["summary"]["ops"]),
        "headline": {
            "timed_pairs": len(pairs),
            "git_lfs_lower_median": sum(pair["factor"] > 1 for pair in pairs),
            "restores_attempted": len(restores),
            "restores_verified": sum(verified.values()),
            "restores_verified_by_system": dict(sorted(verified.items())),
        },
        "failed_units": [
            unit for unit in source["summary"]["units"] if unit["status"] != "complete"
        ],
        "failures": [row for row in rows if row["invalid"]],
        "unsupported": [row for row in rows if row["skipped"]],
        "pairs": pairs,
        "ops": rows,
    }
