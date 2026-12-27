import json
import math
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


def stream_summary(case):
    trials = case["trials"]
    arms = ("cpu", "cpu_index", "compact", "overlap")
    expected = {(r, arm) for r in range(5) for arm in arms}
    if (
        len(trials) != len(expected)
        or case["verified_trials"] != len(trials)
        or {(t["round"], t["arm"]) for t in trials} != expected
        or len(set(case["input_blake3"])) != 4
    ):
        raise ValueError("Incomplete stream trials")
    n = case["triangles_each"]
    for t in trials:
        if len(t["meshes"]) != 4:
            raise ValueError("Incomplete input batch")
        for current, first in zip(t["meshes"], trials[0]["meshes"]):
            if any(current[k] != first[k] for k in ("geometry", "frame_bytes")):
                raise ValueError("Changed output")
            gpu = current["gpu"]
            if bool(gpu) != (t["arm"] in ("compact", "overlap")):
                raise ValueError("Wrong execution path")
            if gpu and (
                gpu["transfer"]["up_bytes"] != n * 36 or gpu["transfer"]["down_bytes"] != n * 4
            ):
                raise ValueError("Incorrect stream transfer size")
    print("| Arm | Batch ms | ms/mesh | M triangles/s | Foreground wait ms/batch |")
    print("|---|---:|---:|---:|---:|")
    for arm in arms:
        runs = [t for t in trials if t["round"] > 0 and t["arm"] == arm]
        total = median(t["total_ms"] for t in runs)
        wait = median(sum(m["gpu"]["wait_ms"] for m in t["meshes"] if m["gpu"]) for t in runs)
        print(f"| {arm} | {total:.2f} | {total / 4:.2f} | {n * 4 / total / 1e3:.2f} | {wait:.2f} |")


def ranked_rows(case):
    methods = ("cpu", "cpu_index", "cpu_scatter", "cpu_rank", "cuda", "vulkan")
    n = case["triangles"]
    trials = case["trials"]
    counts = set()
    rows = {}
    if case["verified_trials"] != 42 or len(trials) != 42:
        raise ValueError("Expected seven rounds of six methods")
    for index, trial in enumerate(trials):
        r, position = divmod(index, 6)
        if trial["round"] != r or trial["arm"] != trials[(position + r) % 6]["arm"]:
            raise ValueError("Unbalanced trial order")
    for method in methods:
        runs = [t for t in trials if t["arm"] == method]
        if [t["round"] for t in runs] != list(range(7)):
            raise ValueError("Missing paired observation")
        for t in runs:
            gpu = method in ("cuda", "vulkan")
            data = t["transfer"]
            if gpu != bool(data):
                raise ValueError("Missing transfer measurement or unexpected GPU use")
            if gpu or method == "cpu_rank":
                counts.add(t["unique"])
            if gpu and (
                data["up_bytes"] != 36 * n or data["down_bytes"] != 12 * (n + t["unique"]) + 4
            ):
                raise ValueError("Unexpected dictionary transfer")
        rows[method] = runs[1:]
    if len(counts) != 1 or not 0 < counts.pop() <= min(3 * n, 2**21):
        raise ValueError("Vertex dictionary counts disagree")
    return rows


def vehicle_totals(report, results):
    sources = report["drivaer"]
    inputs = sources["inputs"]
    counts = sources["surface_triangles"]
    raw = {c["name"] for c in report["raw_controls"]}
    groups = set(inputs) - raw - {"deflectors"}
    expected = {
        (series, Path(name).stem)
        for series, files in inputs.items()
        if isinstance(files, dict)
        for name in files
    }
    if (
        set(counts) != {"2a", "2b"}
        or len(groups) != 6
        or any(set(parts) != groups for parts in counts.values())
        or any(set(inputs[group]) != {"2a.stl", "2b.stl"} for group in groups)
        or len(raw) != 1
        or raw != {k for k, v in inputs.items() if isinstance(v, str)}
        or expected != {key for key in results if key[0] != "wing"}
    ):
        raise ValueError("Missing DrivAer inputs")
    print("\nVehicle totals: sums of separate part medians (ms).")
    print(
        "| Revision | Triangles | CPU | Best CPU | CUDA | Vulkan | Reused cells | New B | Stored B |"
    )
    print("|---|---:|---:|---:|---:|---:|---:|---:|---:|")
    for tag, parts in counts.items():
        cases = [results[series, tag] for series in parts]
        if any(case["triangles"] != parts[case["series"]] for case, _ in cases):
            raise ValueError("Unexpected surface size")
        columns = ("cpu", "best", "cuda", "vulkan")
        times = " | ".join(f"{sum(t[k] for _, t in cases):.2f}" for k in columns)
        cells = sum(c["cells"] for c, _ in cases)
        reused = sum(c["storage"]["reused_cells"] for c, _ in cases)
        added = sum(c["storage"]["added_bytes"] for c, _ in cases)
        stored = sum(c["storage"]["stored_bytes"] for c, _ in cases)
        print(
            f"| {tag} | {sum(parts.values())} | {times} | {reused}/{cells} | {added} | {stored} |"
        )


def history_summary(report):
    for control in report["raw_controls"]:
        values = control["total_ms"]
        if (
            control["verified_trials"] != 7
            or len(values) != 7
            or control["encoding"] != "raw-cdc"
            or not all(math.isfinite(t) and t > 0 for t in values)
        ):
            raise ValueError("Invalid raw control")
        print(f"{control['name']} raw CDC: {median(values[1:]):.2f} ms, {control['frame_bytes']} B")
    print("Warm medians from binary bytes through storage of new frames (ms).")
    print(
        "| Series | Revision | CPU | Best CPU | CUDA | Vulkan | Reused cells | New B | Stored B |"
    )
    print("|---|---|---:|---:|---:|---:|---:|---:|---:|")
    totals = {}
    results = {}
    for case in report["results"]:
        name = case["name"]
        series = case["series"]
        storage = case["storage"]
        before, chunks = totals.get(series, (0, 0))
        added = storage["added_bytes"]
        stored = storage["stored_bytes"]
        reused = storage["reused_cells"]
        if (
            (series, name) in results
            or stored != before + added
            or storage["stored_chunks"] != chunks + storage["added_chunks"]
            or not 0 <= added <= case["frame_bytes"]
            or not 0 <= storage["added_chunks"] <= storage["occurrences"]
            or bool(added) != bool(storage["added_chunks"])
            or not 0 <= reused <= case["cells"] < storage["occurrences"]
            or (not before and (reused or not added))
            or case["input_bytes"] < 84 + 50 * case["triangles"]
        ):
            raise ValueError("Inconsistent revision accounting")
        totals[series] = stored, storage["stored_chunks"]
        rows = ranked_rows(case)
        for trial in case["trials"]:
            stages = [trial[k] for k in ("parse_ms", "rank_ms", "encode_ms", "store_ms")]
            if (
                not all(math.isfinite(t) and t >= 0 for t in stages)
                or not math.isfinite(trial["total_ms"])
                or not 0 < sum(stages) <= trial["total_ms"] + 1e-6
            ):
                raise ValueError("Invalid history timing")
        times = {k: median(t["total_ms"] for t in runs) for k, runs in rows.items()}
        best = min(t for k, t in times.items() if k.startswith("cpu"))
        results[series, name] = case, times | {"best": best}
        print(
            f"| {series} | {name} | {times['cpu']:.2f} | {best:.2f} | {times['cuda']:.2f} | "
            f"{times['vulkan']:.2f} | {reused}/{case['cells']} | {added} | {stored} |"
        )
    if "drivaer" in report:
        vehicle_totals(report, results)


def ranked_summary(cases):
    print("Warm medians in ms. Speedup compares application time through compression.")
    print("| Input | Method | Rank | Encode | zstd | Total | vs best CPU | Paired wins |")
    print("|---|---|---:|---:|---:|---:|---:|---:|")
    for case in cases:
        rows = ranked_rows(case)
        fields = ("rank_ms", "encode_ms", "zstd_ms", "total_ms")
        times = {k: [median(t[f] for t in runs) for f in fields] for k, runs in rows.items()}
        best = min((k for k in rows if k.startswith("cpu")), key=lambda k: times[k][-1])
        for method, runs in rows.items():
            speedup = times[best][-1] / times[method][-1]
            wins = sum(t["total_ms"] < b["total_ms"] for t, b in zip(runs, rows[best]))
            paired = "—" if method == best else f"{wins}/6"
            cells = " | ".join(f"{v:.2f}" for v in times[method])
            print(f"| {case['name']} | {method} | {cells} | {speedup:.2f}× | {paired} |")


def summarize(report):
    if report["check_only"] or report["device"] == "Cpu" or report["backend"] != "Vulkan":
        raise ValueError("Hardware measurements required")
    if report["schema"] == "talos.gpu-stream.v1":
        stream_summary(report["results"][0])
        return
    if report["schema"] == "talos.gpu-ranked.v1":
        ranked_summary(report["results"])
        return
    if report["schema"] == "talos.gpu-history.v1":
        history_summary(report)
        return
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
