"""Time the actual store and restore paths for the seven extension targets."""

import argparse
import json
import os
import platform
import subprocess
import tempfile
import time
from pathlib import Path

import scale
import vehicles
from geometry import ROOT, file_info
from talos_ci import _native
from talos_ci.vcs import TalosRepository


def read(name):
    return json.loads((ROOT / "research" / f"{name}.json").read_text())


def timed(operation, *args, **kwargs):
    start = time.perf_counter_ns()
    result = operation(*args, **kwargs)
    return (time.perf_counter_ns() - start) / 1e9, result


def compare_bytes(original: Path, restored: Path) -> None:
    """Independent, bounded comparison outside the measured interval, including EOF."""
    with original.open("rb") as source, restored.open("rb") as output:
        while block := source.read(1 << 20):
            if output.read(len(block)) != block:
                raise ValueError(f"Reconstructed bytes differ: {restored}")
        if output.read(1):
            raise ValueError(f"Reconstruction has trailing bytes: {restored}")


def frames(store):
    return sum(p.stat().st_size for p in (store / "chunks").rglob("*.chk"))


def points(work, pair):
    tool = scale.TOOLS / "polymesh_points"
    patch, restored = work / "patch", work / "decoded"
    base = pair["base"]
    write, _ = timed(
        subprocess.check_output, [tool, "encode", base, pair["target"], patch, work / "map", work]
    )
    restore, _ = timed(subprocess.check_output, [tool, "decode", base, patch, restored])
    scale.verified(pair["target"], restored)
    compare_bytes(pair["target"], restored)
    return write, restore, patch.stat().st_size


def chunks(work, pair):
    tool = scale.TOOLS / "study_cdc"
    store, restored = work / "cas", work / "decoded"
    if "base" in pair:
        subprocess.check_output([tool, "cdc-encode", pair["base"], store])
    before = frames(store)
    write, layout = timed(
        subprocess.check_output, [tool, "cdc-encode", pair["target"], store], text=True
    )
    restore, _ = timed(
        subprocess.check_output, [tool, "cdc-decode", store, layout.strip(), restored]
    )
    scale.verified(pair["target"], restored)
    compare_bytes(pair["target"], restored)
    return write, restore, frames(store) - before


def repository(work, pair):
    repo = TalosRepository.init(work, offline=True)
    (work / ".talosignore").unlink(missing_ok=True)
    store = work / ".talos/store"
    base, target, expected = pair
    vehicles.stage(work, base)
    repo.add(["."], force_raw_cdc=True)
    repo.commit("base", author="Storage benchmark <benchmark@example.invalid>")
    vehicles.remove_workspace_files(work, set(base))
    before = frames(store)
    vehicles.stage(work, target)
    write, _ = timed(repo.add, ["."], force_raw_cdc=True)
    rev = repo.commit("target", author="Storage benchmark <benchmark@example.invalid>")
    # Unlink every staged hard link before requesting a clean checkout.
    vehicles.remove_workspace_files(work, set(target))
    restore, _ = timed(repo.checkout, rev, force=True)
    vehicles.verify_workspace(work, expected)
    for name, source in target.items():
        compare_bytes(source, work / name)
    return write, restore, frames(store) - before


def measure(root, name, operation, pair, raw, expected):
    trials = []
    for _ in range(3):
        with tempfile.TemporaryDirectory(dir=root) as work:
            write, restore, stored = operation(Path(work), pair)
            if stored != expected:
                raise ValueError(f"{name}: {stored} bytes, expected {expected}")
            trials.append({"write_s": write, "restore_s": restore, "verified": True})
    print(name, trials, flush=True)
    return {
        "path": operation.__name__,
        "input_bytes": raw,
        "stored_bytes": expected,
        "trials": trials,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("corpus", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    root = args.corpus.resolve()
    if os.getenv("RAYON_NUM_THREADS") != "2":
        parser.error("set RAYON_NUM_THREADS=2 before starting the process")
    timings = {}
    meshes = read("results/scale")["results"]
    with tempfile.TemporaryDirectory(dir=root) as tmp:
        _, pairs = scale.prepare(root / "scale", read("datasets/scale")["datasets"], Path(tmp))
        for key, pair in pairs.items():
            info = meshes[key]
            if {k: file_info(v) for k, v in pair.items()} != info["inputs"]:
                raise ValueError(f"Unrecognized inputs for {key}")
            if "native_points" in info:
                method, stored = points, info["native_points"]["patch"]["bytes"]
            else:
                method, stored = chunks, info["fastcdc"]["target"]["new_framed_bytes"]
            timings[key] = measure(
                root, key, method, pair, info["inputs"]["target"]["bytes"], stored
            )

    snapshots = read("datasets/vehicles")["snapshots"]
    for case in read("results/vehicles")["results"]:
        pair = {}
        for role in ("base", "target"):
            if role not in case:
                continue
            snapshot = snapshots[case[role]]
            paths = {row["name"]: root / "vehicles" / row["path"] for row in snapshot["files"]}
            if {k: file_info(v) for k, v in paths.items()} != vehicles.expected_files(snapshot):
                raise ValueError(f"Unrecognized snapshot {case[role]}")
            pair[role] = paths
        if case["engine"] == "study_cdc":
            (target,) = pair["target"].values()
            method, inputs = chunks, {"target": target}
            stored = case["fresh_target"]["framed_chunk_bytes"]
        else:
            method = repository
            inputs = (
                pair["base"],
                pair["target"],
                vehicles.expected_files(snapshots[case["target"]]),
            )
            stored = case["target_added_to_base"]["framed_chunk_bytes"]
        key = case["id"]
        timings[key] = measure(root, key, method, inputs, case["target_raw_bytes"], stored)
    report = {
        "revision": subprocess.check_output(
            ["git", "rev-parse", "HEAD"], cwd=ROOT, text=True
        ).strip(),
        "python": platform.python_version(),
        "rayon_threads": 2,
        "clock": "perf_counter_ns, wall time, process startup included for points and chunks",
        "verification": "Every original byte, length and SHA-256; paths for repositories; stored lengths vs study",
        "tools": {
            tool.name: file_info(tool)
            for tool in (
                scale.TOOLS / "polymesh_points",
                scale.TOOLS / "study_cdc",
                Path(_native.__file__),
            )
        },
        "results": timings,
    }
    args.output.write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    main()
