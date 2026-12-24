from __future__ import annotations

import random
import statistics
from collections import defaultdict
from itertools import product

from .custody import StudyError, digest
from .summary import classify, unit_states

SCHEMA = "talos-transfer-comparison/1"
THRESHOLDS = {
    "competitive_upper": 1.05,
    "at_least_as_fast_upper": 1.0,
    "material_upper": 0.9,
    "behind_lower": 1.05,
    "confidence": 0.95,
    "resamples": 10000,
    "minimum_pairs": 10,
    "minimum_sessions": 2,
    "minimum_pairs_short": 30,
    "short_command_s": 1.0,
}
CELL = ("dataset", "transport", "op", "revision")
RESTORED = ("clone.", "pull.", "switch.")
TRANSFERS = ("push.", "edit.push", "clone.", "pull.", "partial.")
SHARED = ("dataset", "limits", "harness", "transports", "kinds", "thresholds", "host", "builds")


def compatible(manifests: list[dict]) -> None:
    if len({manifest["run_id"] for manifest in manifests}) != len(manifests):
        raise StudyError("the same run was supplied twice")
    first = manifests[0]["plan"]
    for manifest in manifests:
        plan = manifest["plan"]
        if digest(plan["thresholds"]) != digest(THRESHOLDS):
            raise StudyError("a run was planned under different thresholds")
        changed = [key for key in SHARED if digest(plan[key]) != digest(first[key])]
        if changed:
            raise StudyError(f"the runs are not comparable: {', '.join(changed)} differ")


def interval(ratios: dict[str, list[float]], seed: int, family: int) -> tuple[float, float]:
    rng = random.Random(seed)
    resamples = THRESHOLDS["resamples"] * family
    medians = sorted(
        statistics.median(
            [value for points in ratios.values() for value in rng.choices(points, k=len(points))]
        )
        for _ in range(resamples)
    )
    tail = (1 - THRESHOLDS["confidence"]) / 2 / family
    last = len(medians) - 1
    return medians[int(tail * last)], medians[last - int(tail * last)]


def speed_label(lower: float, upper: float) -> str:
    if upper < THRESHOLDS["at_least_as_fast_upper"]:
        return "faster"
    if upper <= THRESHOLDS["at_least_as_fast_upper"]:
        return "at_least_as_fast"
    if upper <= THRESHOLDS["competitive_upper"]:
        return "competitive"
    if lower > THRESHOLDS["behind_lower"]:
        return "behind"
    return "inconclusive"


def _blocks(records: list[dict]) -> dict[tuple, dict]:
    blocks = defaultdict(dict)
    for record in records:
        block = (record["session"], record["run_id"], record["trial"], record["kind"])
        blocks[block][record["sample"]] = record
    return blocks


def _elapsed(samples: dict) -> float:
    return statistics.fmean(record["metrics"]["wall_s"] for record in samples.values())


def coverage(record: dict) -> dict | None:
    op, contract = record["op"], record.get("contract")
    if contract is None and op.startswith("startup."):
        contract = {"process": op}
    elif contract is None and op.startswith("switch."):
        contract = {"worktree": "complete revision"}
    if not contract or None in contract.values():
        return None
    restored = record.get("verified") if op.startswith(RESTORED) else None
    return {"contract": contract, "restored": restored, "outcome": record.get("outcome")}


def _unequal_work(ours: dict, theirs: dict) -> tuple[str, str] | None:
    pairs = [
        (ours[block][sample], theirs[block][sample]) for block in ours for sample in ours[block]
    ]
    done = [(coverage(a), coverage(b)) for a, b in pairs]
    differing = sum(None not in pair and digest(pair[0]) != digest(pair[1]) for pair in done)
    if differing:
        return "different_contract", f"{differing} of {len(pairs)} paired samples did other work"
    if any(None in pair for pair in done):
        mixed = any((a["system"] == "talos") != (b["system"] == "talos") for a, b in pairs)
        if mixed and pairs[0][0]["op"] == "fetch.noop":
            return "different_contract", "the arms validate an unchanged fetch differently"
        return "unmeasured", "the completed work was not recorded, so it cannot be compared"
    if len({digest(work) for work, _ in done}) != 1:
        return "different_contract", "the completed work changed between trials"
    return None


def _gap(sides: dict[str, dict], units: dict[str, dict]) -> dict | None:
    for name, states in units.items():
        broken = set(states.values()) - {"complete", "missing", "blocked"}
        if broken:
            reasons = [f"unit_{status}" for status in sorted(broken)]
            return {"label": "invalid", "side": name, "reasons": reasons}
    for name, states in units.items():
        if set(states.values()) != {"complete"} or sides[name].keys() != states.keys():
            return {"label": "unmeasured", "reasons": ["missing paired trials"]}
    samples = {tuple(sorted(block)) for blocks in sides.values() for block in blocks.values()}
    if samples != {tuple(range(1, len(min(samples)) + 1))}:
        return {"label": "unmeasured", "reasons": ["uneven processes per block"]}
    return None


def judge(sides: dict[str, list[dict]], units: dict[str, dict], seed: int, family: int) -> dict:
    result = {
        "attempted": {name: len(records) for name, records in sides.items()},
        "contracts": {name: _contracts(records) for name, records in sides.items()},
    }
    everything = [record for records in sides.values() for record in records]
    if skipped := {record["skipped"] for record in everything if "skipped" in record}:
        return {**result, "label": "unsupported", "reasons": sorted(skipped)}
    for name, records in sides.items():
        if reasons := sorted({cause for record in records for cause in record["invalid"]}):
            return {**result, "label": "invalid", "side": name, "reasons": reasons}
    blocks = {name: _blocks(records) for name, records in sides.items()}
    if gap := _gap(blocks, units):
        return {**result, **gap}
    ours, theirs = blocks["candidate"], blocks["baseline"]
    if unequal := _unequal_work(ours, theirs):
        return {**result, "label": unequal[0], "reasons": [unequal[1]]}
    ratios = defaultdict(list)
    for key in sorted(ours):
        ratios[key[0]].append(_elapsed(ours[key]) / _elapsed(theirs[key]))
    points = [value for values in ratios.values() for value in values]
    typical = statistics.median(map(_elapsed, theirs.values()))
    result.update(
        pairs=len(points),
        sessions=len(ratios),
        processes_per_block=len(next(iter(ours.values()))),
        median_ratio=statistics.median(points),
        ratios=dict(ratios),
    )
    if any(r["transport"] == "http" and r["system"] != "talos" for r in everything):
        reason = "screening only: the laboratory Git server cannot support a product claim"
        return {**result, "label": "unmeasured", "reasons": [reason]}
    short = typical < THRESHOLDS["short_command_s"]
    needed = THRESHOLDS["minimum_pairs_short" if short else "minimum_pairs"]
    if len(points) < needed or len(ratios) < THRESHOLDS["minimum_sessions"]:
        sessions = THRESHOLDS["minimum_sessions"]
        reason = f"screening only: a claim needs {needed} valid pairs over {sessions} sessions"
        return {**result, "label": "unmeasured", "reasons": [reason]}
    lower, upper = interval(ratios, seed, family)
    label = speed_label(lower, upper)
    material = label == "faster" and upper <= THRESHOLDS["material_upper"]
    return {**result, "label": label, "interval": [lower, upper], "material": material}


def _contracts(records: list[dict]) -> list:
    found = {digest(item.get("contract")): item.get("contract") for item in records}
    return [found[key] for key in sorted(found)]


def _linked(runs: list[tuple[dict, list[dict]]], arms: set[str]) -> list[str]:
    return sorted(
        {
            record["arm"]
            for _, records in runs
            for record in records
            if record.get("about") == "hard_links"
            and record["shared_files"]
            and record["arm"] in arms
        }
    )


def _disclosures(cell: tuple, linked: list[str]) -> list[str]:
    _, transport, op, _ = cell
    shown = []
    if transport == "fs" and linked and op.startswith(TRANSFERS):
        names = ", ".join(linked)
        shown.append(f"only these arms share hard links with the filesystem remote: {names}")
    if op == "fetch.noop":
        shown.append("an ordinary Talos fetch rechecks stored history; Git compares references")
    if transport == "http":
        shown.append("Git arms use the laboratory HTTP server, not a production Git LFS host")
    return shown


def _require_full_schedule(manifest: dict) -> None:
    plan = manifest["plan"]
    planned = sorted((unit["kind"], unit["arm"], unit["trial"]) for unit in plan["schedule"])
    full = sorted(product(plan["kinds"], plan["builds"], range(1, plan["trials"] + 1)))
    if planned != full or len({unit["id"] for unit in plan["schedule"]}) != len(full):
        raise StudyError(f"the schedule of {manifest['run_id']} does not cover every planned trial")


def _planned(manifest: dict, records: list[dict]) -> list[dict]:
    plan, states = manifest["plan"], unit_states(records)
    return [
        {
            **unit,
            "run_id": manifest["run_id"],
            "status": states.get(unit["id"], "missing"),
            "block": (plan["session"], manifest["run_id"], unit["trial"], unit["kind"]),
        }
        for unit in plan["schedule"]
    ]


def compare(runs: list[tuple[dict, list[dict]]], candidate: str, baseline: str, family: int):
    if not runs:
        raise StudyError("compare needs at least one run")
    if family < 1:
        raise StudyError("the family size must be positive")
    compatible([manifest for manifest, _ in runs])
    known = runs[0][0]["plan"]["builds"]
    if candidate == baseline or not {candidate, baseline} <= known.keys():
        raise StudyError(f"choose two different arms from {sorted(known)}")
    names = {candidate: "candidate", baseline: "baseline"}
    cells, planned = defaultdict(lambda: {"candidate": [], "baseline": []}), []
    for manifest, records in runs:
        _require_full_schedule(manifest)
        planned += [unit for unit in _planned(manifest, records) if unit["arm"] in names]
        for record in classify(manifest, records):
            if record["arm"] in names:
                cells[tuple(record[key] for key in CELL)][names[record["arm"]]].append(record)
    missing = [
        {"run_id": unit["run_id"], "unit": unit["id"], "status": unit["status"]}
        for unit in planned
        if unit["status"] != "complete"
    ]
    seed = min((manifest["run_id"], manifest["plan"]["seed"]) for manifest, _ in runs)[1]
    linked = _linked(runs, {candidate, baseline})
    rows = []
    for key, sides in sorted(cells.items(), key=lambda item: str(item[0])):
        kinds = {record.get("kind") for records in sides.values() for record in records}
        units = {"candidate": {}, "baseline": {}}
        for unit in planned:
            if unit["kind"] in kinds:
                units[names[unit["arm"]]][unit["block"]] = unit["status"]
        verdict = judge(sides, units, seed, family)
        shown = _disclosures(key, linked)
        rows.append({**dict(zip(CELL, key, strict=True)), **verdict, "disclosures": shown})
    return {
        "schema": SCHEMA,
        "candidate": candidate,
        "baseline": baseline,
        "builds": {name: known[name] for name in (candidate, baseline)},
        "runs": sorted(manifest["run_id"] for manifest, _ in runs),
        "thresholds": THRESHOLDS,
        "bootstrap": {"seed": seed, "family": family, "strata": "session"},
        "incomplete_units": missing,
        "cells": rows,
    }
