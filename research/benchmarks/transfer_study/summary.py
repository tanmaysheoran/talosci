from __future__ import annotations

import math
import statistics
from collections import Counter, defaultdict
from itertools import chain, pairwise

from .custody import digest

SCHEMA = "talos-transfer-summary/1"
RESTORING = ("clone.", "pull.", "switch.", "partial.")
PUBLISHING = ("push.", "edit.push")
METRICS = (
    "wall_s",
    "user_s",
    "sys_s",
    "cpu_s",
    "max_rss_bytes",
    "read_bytes",
    "write_bytes",
    "disk_high_water_bytes",
    "requests",
    "connections",
    "upload_bytes",
    "download_bytes",
    "server_cpu_s",
    "server_peak_rss_bytes",
    "server_read_bytes",
    "server_write_bytes",
)
KEY = ("dataset", "arm", "system", "transport", "op", "revision")
TAIL_SAMPLES = 30


def positive(value) -> bool:
    number = isinstance(value, int | float) and not isinstance(value, bool)
    return number and math.isfinite(value) and value > 0


def outcome_reasons(record: dict) -> list[str]:
    reasons = []
    if record.get("ok") is not True:
        reasons.append(record.get("category") or "failed")
    if not positive(record.get("wall_s")):
        reasons.append("bad_time")
    if record["op"].startswith(RESTORING) and not record.get("verified"):
        reasons.append("unverified_restore")
    return reasons


def study_reasons(record: dict, manifest: dict, windows: dict, guards: dict) -> list[str]:
    plan, reasons = manifest["plan"], outcome_reasons(record)
    if record.get("limits") != digest(plan["limits"]):
        reasons.append("wrong_limits")
    if record.get("inputs") != plan["dataset"]["inputs_digest"]:
        reasons.append("wrong_inputs")
    if record.get("build") != plan["builds"].get(record["arm"], {}).get("digest"):
        reasons.append("wrong_build")
    if guards.get(record["unit"]) is not True:
        reasons.append("unproven_inputs")
    if record["op"].startswith(PUBLISHING) and not record.get("published"):
        reasons.append("unconfirmed_publication")
    if not _timed_inside(record, windows.get(record["unit"]), plan["limits"]["timeout_s"]):
        reasons.append("bad_time")
    if record["transport"] == "http" and not _accounted(record, plan["limits"]["wire"]):
        reasons.append("missing_accounting")
    return list(dict.fromkeys(reasons))


def _timed_inside(record: dict, window: tuple | None, timeout: float) -> bool:
    steps = record.get("steps") or []
    outer, *spans = (
        tuple(item.get(key) for key in ("started_ns", "ended_ns", "wall_s"))
        for item in (record, *steps)
    )
    if not window or not spans or not all(map(positive, (*window, *outer, *chain(*spans)))):
        return False
    exact = all(
        start < end and wall <= timeout and math.isclose(wall, (end - start) / 1e9, abs_tol=1e-6)
        for start, end, wall in spans
    )
    ordered = all(before[1] <= after[0] for before, after in pairwise(spans))
    enclosed = (spans[0][0], spans[-1][1]) == outer[:2]
    bounded = window[0] <= outer[0] < outer[1] <= window[1]
    total = math.isclose(sum(span[2] for span in spans), outer[2], abs_tol=1e-6)
    return exact and ordered and enclosed and bounded and total


def _accounted(record: dict, wire: str) -> bool:
    if record.get("requests") is None or record.get("server") is None:
        return False
    counted = record.get("wire")
    if wire == "relay":
        return counted is not None and not counted["relay_errors"] and not counted["open_after"]
    return True


def flatten(record: dict) -> dict:
    values = {key: record.get(key) for key in METRICS}
    if None not in (record.get("user_s"), record.get("sys_s")):
        values["cpu_s"] = record["user_s"] + record["sys_s"]
    requests, server, wire = (record.get(key) or {} for key in ("requests", "server", "wire"))
    values["requests"] = requests.get("total")
    values["connections"] = wire.get("connections")
    values["upload_bytes"] = wire.get("client_to_server_bytes")
    values["download_bytes"] = wire.get("server_to_client_bytes")
    for source in ("cpu_s", "peak_rss_bytes", "read_bytes", "write_bytes"):
        values[f"server_{source}"] = server.get(source)
    return values


def classify(manifest: dict, records: list[dict]) -> list[dict]:
    windows, guards, seen = defaultdict(lambda: [None, None]), {}, Counter()
    for record in records:
        if record["type"] in {"unit_start", "unit_end"}:
            position = 0 if record["type"] == "unit_start" else 1
            windows[record["unit"]][position] = record.get("monotonic_ns")
        elif record["type"] == "guard":
            matches = record.get("inputs_digest") == manifest["plan"]["dataset"]["inputs_digest"]
            guards[record["unit"]] = guards.get(record["unit"], True) and record["ok"] and matches
        elif record["type"] == "op":
            seen[_attempt(record)] += 1
    planned = {unit["id"]: unit for unit in manifest["plan"]["schedule"]}
    classified = []
    for record in (item for item in records if item["type"] == "op"):
        row = {**record, "run_id": manifest["run_id"], "session": manifest["plan"]["session"]}
        if "skipped" not in record:
            window = tuple(windows[record["unit"]])
            row["invalid"] = study_reasons(record, manifest, {record["unit"]: window}, guards)
            row["metrics"] = flatten(record)
        unit = planned.get(record["unit"], {})
        if any(unit.get(key) != record.get(key) for key in ("arm", "trial", "kind")) or not unit:
            row.setdefault("invalid", []).append("unplanned_unit")
        if seen[_attempt(record)] > 1:
            row.setdefault("invalid", []).append("duplicate_attempt")
        classified.append(row)
    return classified


def unit_states(records: list[dict]) -> dict[str, str]:
    starts = Counter(record["unit"] for record in records if record["type"] == "unit_start")
    ends = defaultdict(list)
    for record in records:
        if record["type"] == "unit_end":
            ends[record["unit"]].append(record)
    states = {}
    for unit, closing in ends.items():
        status = closing[0]["status"]
        if len(closing) != 1 or starts[unit] != 1:
            status = "inconsistent"
        elif status == "complete" and closing[0]["problems"]:
            status = "failed"
        states[unit] = status
    return states


def _attempt(record: dict) -> tuple:
    keys = ("unit", "transport", "op", "revision", "sample")
    return tuple(record.get(key) for key in keys)


def spread(values: list) -> dict | None:
    values = [value for value in values if value is not None]
    if not values:
        return None
    result = {
        "n": len(values),
        "min": min(values),
        "median": statistics.median(values),
        "max": max(values),
        "points": values,
    }
    if len(values) >= TAIL_SAMPLES:
        result["p95"] = statistics.quantiles(values, n=20, method="inclusive")[18]
    return result


def summarize_ops(records: list[dict]) -> list[dict]:
    groups = defaultdict(list)
    for record in records:
        groups[tuple(record.get(key) for key in KEY)].append(record)
    rows = []
    for key, items in sorted(groups.items(), key=lambda pair: str(pair[0])):
        skipped = [item for item in items if "skipped" in item]
        attempted = [item for item in items if "skipped" not in item]
        valid = [item for item in attempted if not item["invalid"]]
        row = dict(zip(KEY, key, strict=True))
        row.update(
            attempted=len(attempted),
            valid=len(valid),
            invalid=len(attempted) - len(valid),
            skipped=len(skipped),
            verified=sum(bool(item.get("verified")) for item in valid),
        )
        if skipped:
            row["skip_reasons"] = sorted({item["skipped"] for item in skipped})
            evidence = [item["capability"] for item in skipped if item.get("capability")]
            row["capability"] = evidence[0] if evidence else None
        if row["invalid"]:
            causes = Counter(cause for item in attempted for cause in item["invalid"])
            row["invalid_reasons"] = dict(sorted(causes.items()))
            row["errors"] = sorted({i["error"] for i in attempted if i.get("error")})[:3]
        row["metrics"] = {
            name: spread([item["metrics"].get(name) for item in valid]) for name in METRICS
        }
        contracts = {digest(item.get("contract")): item.get("contract") for item in valid}
        row["contracts"] = [contracts[name] for name in sorted(contracts)]
        rows.append(row)
    return rows


def summarize_footprints(records: list[dict]) -> list[dict]:
    groups = defaultdict(list)
    for record in records:
        if record["type"] == "footprint":
            key = ("dataset", "arm", "system", "transport", "where", "stage")
            groups[tuple(record.get(name) for name in key)].append(record["usage"])
    rows = []
    for key, items in sorted(groups.items(), key=lambda pair: str(pair[0])):
        names = ("dataset", "arm", "system", "transport", "where", "stage")
        parts = {name: [item.get(name, item) for item in items] for name in _parts(items[0])}
        usage = {
            name: {
                field: spread([value[field] for value in values])
                for field in ("bytes", "allocated_bytes", "files")
            }
            for name, values in parts.items()
        }
        rows.append({**dict(zip(names, key, strict=True)), "usage": usage})
    return rows


def _parts(item: dict) -> tuple[str, ...]:
    return ("store", "worktree", "total") if "total" in item else ("all",)


def summarize_runs(runs: list[tuple[dict, list[dict]]]) -> dict:
    from .verdict import compatible

    if len(runs) > 1:
        compatible([manifest for manifest, _ in runs])
    classified, footprints, notes, units, missing = [], [], [], [], []
    for manifest, records in runs:
        classified += classify(manifest, records)
        footprints += records
        notes += [
            {key: value for key, value in record.items() if key not in {"prev", "seq"}}
            for record in records
            if record["type"] in {"controls", "preflight"}
            or record.get("about") in {"hard_links", "server", "capabilities", "peer_role"}
        ]
        ended = {r["unit"]: r for r in records if r["type"] == "unit_end"}
        states = unit_states(records)
        for spec in manifest["plan"]["schedule"]:
            end = ended.get(spec["id"])
            if end is None:
                missing.append({"run_id": manifest["run_id"], **spec})
                continue
            fields = {"status": states[spec["id"]], "problems": end["problems"]}
            units.append({"run_id": manifest["run_id"], **spec, **fields})
    rows = summarize_ops(classified)
    return {
        "schema": SCHEMA,
        "evidence": "study",
        "runs": [
            {
                "run_id": manifest["run_id"],
                "plan_digest": manifest["plan_digest"],
                "created": manifest["created"],
                "plan": manifest["plan"],
            }
            for manifest, _ in runs
        ],
        "totals": {
            "attempted": sum(row["attempted"] for row in rows),
            "valid": sum(row["valid"] for row in rows),
            "invalid": sum(row["invalid"] for row in rows),
            "skipped": sum(row["skipped"] for row in rows),
            "verified_restores": sum(row["verified"] for row in rows),
        },
        "units": units,
        "missing_units": missing,
        "ops": rows,
        "footprints": summarize_footprints(footprints),
        "notes": notes,
    }
