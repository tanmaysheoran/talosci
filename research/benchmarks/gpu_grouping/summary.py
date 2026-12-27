import json
import sys
from pathlib import Path
from statistics import median


def measurements(case):
    trials = case["trials"]
    arms = {"cpu", "cpu_index", "full", "compact", "resident"}
    expected = {(r, arm) for r in range(6) for arm in arms}
    actual = {(t["round"], t["arm"]) for t in trials}
    if actual != expected or len(trials) != len(expected) or case["verified_trials"] != len(trials):
        raise ValueError("Incomplete trial schedule")
    for t in trials:
        arm = t["arm"]
        data = t["transfer"]
        if arm.startswith("cpu"):
            if data is not None or t["dispatch_ms"] is not None:
                raise ValueError("Unexpected GPU work")
            continue
        n = case["triangles"]
        if data["up_bytes"] != (0 if arm == "resident" else 36 * n):
            raise ValueError("Unexpected vertex upload")
        if data["down_bytes"] != (40 if arm == "full" else 4) * n:
            raise ValueError("Unexpected readback")
    return {
        arm: sorted(
            (t for t in trials if t["arm"] == arm and t["round"] > 0),
            key=lambda t: t["round"],
        )
        for arm in ("cpu", "cpu_index", "full", "compact", "resident")
    }


def summarize(report):
    if report["check_only"] or report["device"] == "Cpu" or report["backend"] != "Vulkan":
        raise ValueError("Hardware measurements required")
    print("Warm medians in milliseconds; wins compare paired totals against cpu.")
    print(
        "| Input | Arm | Stage in | Upload | Keys | Radix | Readback | Copy out | "
        "Dispatch | Rebuild & refine | Group | Encode | zstd | Total | Wins |"
    )
    print("|" + "---|" * 15)
    for case in report["results"]:
        rows = measurements(case)
        for arm, trials in rows.items():
            values = []
            if trials[0]["transfer"]:
                for key in (
                    "host_stage_ms",
                    "upload_ms",
                    "keys_ms",
                    "radix_ms",
                    "readback_ms",
                    "host_copy_ms",
                ):
                    values.append(median(t["transfer"][key] for t in trials))
                values.append(median(t["dispatch_ms"] for t in trials))
                values.append(median(t["group_ms"] - t["dispatch_ms"] for t in trials))
            else:
                values.extend([None] * 8)
            for key in ("group_ms", "encode_ms", "zstd_ms", "total_ms"):
                values.append(median(t[key] for t in trials))
            wins = sum(t["total_ms"] < cpu["total_ms"] for t, cpu in zip(trials, rows["cpu"]))
            cells = ["—" if x is None else f"{x:.2f}" for x in values]
            cells.append("—" if arm == "cpu" else f"{wins}/{len(trials)}")
            print(f"| {case['name']} | {arm} | " + " | ".join(cells) + " |")


if __name__ == "__main__":
    summarize(json.loads(Path(sys.argv[1]).read_text()))
