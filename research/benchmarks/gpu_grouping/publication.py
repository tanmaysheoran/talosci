import csv
import json
from pathlib import Path
from statistics import median

from summary import measurements, ranked_rows


RESULTS = Path(__file__).resolve().with_name("results")
OUTPUT = RESULTS.parents[3] / "site/research/gpu-stl"
RANKED_SESSIONS = ("rank-t4", "rank-t4-repeat")
SINGLE_MESH_CASES = {"counter.unitsmm.STL", "woman.stl", "wing", "wing-shuffled"}
VEHICLE_PARTS = {
    "body", "hardware-front", "hardware-rear", "notchback-underbody", "tires-front", "tires-rear",
}
HISTORY_CASES = (
    {(part, revision) for part in VEHICLE_PARTS for revision in ("2a", "2b")}
    | {("wing", revision) for revision in ("10", "12", "14", "16", "shuffle", "revert")}
    | {
        ("deflectors", revision)
        for revision in ("0-original", "1-one-side", "2-both-sides", "3-reverse", "4-revert")
    }
)


def load_report(name, study):
    report = json.loads((RESULTS / f"{name}.json").read_text(encoding="utf-8"))
    if (
        report["schema"] != f"talos.gpu-{study}.v1"
        or report["check_only"]
        or report["device"] != "DiscreteGpu"
        or report["backend"] != "Vulkan"
        or report["gpu"] != "Tesla T4"
    ):
        raise ValueError(f"{name}: expected Tesla T4 {study} measurements")
    return report


def require_cases(actual, expected, study):
    if len(actual) != len(expected) or set(actual) != expected:
        raise ValueError(f"{study}: incomplete or duplicate cases")


def ranked_medians(methods):
    return {
        f"{method}_total_ms": median(trial["total_ms"] for trial in trials)
        for method, trials in methods.items()
    }


def history_rows(cases):
    require_cases([(case["series"], case["name"]) for case in cases], HISTORY_CASES, "history")
    rows = []
    for case in cases:
        storage = case["storage"]
        rows.append({
            "series": case["series"],
            "revision": case["name"],
            "triangles": case["triangles"],
            "cells": case["cells"],
            "reused_cells": storage["reused_cells"],
            "added_bytes": storage["added_bytes"],
            "cumulative_bytes": storage["stored_bytes"],
            "standalone_frame_bytes": case["frame_bytes"],
            **ranked_medians(ranked_rows(case)),
        })
    return rows


def ranked_session_rows(session, cases):
    require_cases([case["name"] for case in cases], SINGLE_MESH_CASES, session)
    rows = []
    for case in cases:
        methods = ranked_rows(case)
        transfer = methods["cuda"][0]["transfer"]
        rows.append({
            "session": session,
            "input": case["name"],
            "triangles": case["triangles"],
            "up_bytes": transfer["up_bytes"],
            "down_bytes": transfer["down_bytes"],
            **ranked_medians(methods),
        })
    return rows


def grouping_rows(cases):
    require_cases([case["name"] for case in cases], SINGLE_MESH_CASES, "grouping")
    rows = []
    for case in cases:
        for arm, trials in measurements(case).items():
            transfers = [trial["transfer"] for trial in trials if trial["transfer"] is not None]
            rows.append({
                "input": case["name"],
                "arm": arm,
                "triangles": case["triangles"],
                "total_ms": median(trial["total_ms"] for trial in trials),
                "up_bytes": transfers[0]["up_bytes"] if transfers else 0,
                "down_bytes": transfers[0]["down_bytes"] if transfers else 0,
                "device_upload_ms": median(t["upload_ms"] for t in transfers) if transfers else None,
                "device_readback_ms": median(t["readback_ms"] for t in transfers) if transfers else None,
                "encode_ms": median(trial["encode_ms"] for trial in trials),
            })
    return rows


def main():
    history = history_rows(load_report("history-t4", "history")["results"])
    ranked = []
    for session in RANKED_SESSIONS:
        ranked.extend(ranked_session_rows(session, load_report(session, "ranked")["results"]))
    grouping = grouping_rows(load_report("t4", "grouping")["results"])

    OUTPUT.mkdir(parents=True, exist_ok=True)
    for name, rows in (("history", history), ("ranked", ranked), ("grouping", grouping)):
        with (OUTPUT / f"{name}.csv").open("w", encoding="utf-8", newline="") as output:
            writer = csv.DictWriter(output, fieldnames=list(rows[0]), lineterminator="\n")
            writer.writeheader()
            writer.writerows(rows)


if __name__ == "__main__":
    main()
