#!/usr/bin/env python3
"""Benchmark lossless Talos point geometry deltas and controls on Linux."""

import argparse
import fcntl
import hashlib
import json
import os
import platform
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
LOCK = Path("/tmp/opencode/mesh-study.lock")
CASES = {
    "local": None,
    "perm1": 1,
    "perm5": 5,
    "permuted10": 10,
    "perm25": 25,
    "perm50": 50,
    "perm75": 75,
    "permuted": 100,
    "unrelated": None,
}
METHODS = (
    "polymesh_points",
    "fastcdc+zstd3",
    "byte-shuffle+zstd3",
    "same-index-xor-shuffle+zstd3",
)
TRIALS = 3


def sha256(path):
    with path.open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest()


def measure(command, env, time_bin):
    # GNU time forks the measured child from a small process, so RSS from
    # the Python controller (including previous verification) is not inherited.
    with tempfile.NamedTemporaryFile(dir=LOCK.parent) as memory:
        if time_bin:
            command = [time_bin, "-f", "%M", "-o", memory.name, "--", *command]
        start = time.perf_counter_ns()
        child = subprocess.run(command, check=True, stdout=subprocess.PIPE, env=env)
        elapsed = (time.perf_counter_ns() - start) / 1e9
        rss = int(memory.read()) if time_bin else None
        return elapsed, rss, child.stdout.decode().strip()


def stored_files(root):
    return {path.relative_to(root) for path in root.rglob("*") if path.is_file()}


def file_info(path):
    return {"bytes": path.stat().st_size, "sha256": sha256(path)}


def trial(method, base, target, expected_hash, binaries, env, time_bin):
    points, controls = binaries
    with tempfile.TemporaryDirectory(dir=LOCK.parent) as temporary:
        scratch = Path(temporary)
        patch = scratch / "points.delta"
        output = scratch / "points.decoded"
        if method == "fastcdc+zstd3":
            store = scratch / "store"
            subprocess.run(
                [controls, "cdc-encode", base, store],
                check=True,
                stdout=subprocess.DEVNULL,
                env=env,
            )
            baseline = stored_files(store)
            encode = [controls, "cdc-encode", target, store]
        elif method == "polymesh_points":
            encode = [points, "encode", base, target, patch, scratch / "pairing", scratch]
            decode = [points, "decode", base, patch, output]
        elif method == "byte-shuffle+zstd3":
            encode = [controls, "shuffle-encode", target, patch]
            decode = [controls, "shuffle-decode", patch, output]
        else:
            encode = [controls, "xor-encode", base, target, patch]
            decode = [controls, "xor-decode", base, patch, output]

        encode_s, encode_rss, stdout = measure(encode, env, time_bin)
        if method == "fastcdc+zstd3":
            decode = [controls, "cdc-decode", store, stdout, output]
            artifacts = {
                path.as_posix(): file_info(store / path)
                for path in sorted(stored_files(store) - baseline)
            }
        else:
            artifacts = {patch.name: file_info(patch)}

        decode_s, decode_rss, _ = measure(decode, env, time_bin)
        actual_hash = sha256(output)
        if actual_hash != expected_hash or output.read_bytes() != target.read_bytes():
            raise RuntimeError(f"{method}: decoded bytes differ from {target}")

        return {
            "bytes": sum(info["bytes"] for info in artifacts.values()),
            "encode_s": encode_s,
            "decode_s": decode_s,
            "encode_rss_kib": encode_rss,
            "decode_rss_kib": decode_rss,
            "decoded_sha256": actual_hash,
        }, artifacts


def run(inputs, binaries, time_bin):
    env = os.environ | {"RAYON_NUM_THREADS": "1"}
    files = {case: inputs / case / "points" for case in ("base", *CASES)}
    rows = []
    with LOCK.open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        identities = {case: file_info(path) for case, path in files.items()}
        manifest_path = inputs / "inputs.json"
        manifest = json.loads(manifest_path.read_text()) if manifest_path.is_file() else None
        if manifest is not None and manifest["files"] != identities:
            raise ValueError("input files differ from inputs.json")
        for case, percent in CASES.items():
            for method in METHODS:
                runs = [
                    trial(
                        method,
                        files["base"],
                        files[case],
                        identities[case]["sha256"],
                        binaries,
                        env,
                        time_bin,
                    )
                    for _ in range(TRIALS)
                ]
                samples, artifacts = zip(*runs)
                if any(other != artifacts[0] for other in artifacts[1:]):
                    raise RuntimeError(f"{case}/{method}: stored artifacts differ between trials")
                rows.append(
                    {
                        "case": case,
                        "permuted_percent": percent,
                        "method": method,
                        "bytes": samples[0]["bytes"],
                        "encode_s": statistics.median(sample["encode_s"] for sample in samples),
                        "decode_s": statistics.median(sample["decode_s"] for sample in samples),
                        "rss_kib": max(
                            max(s["encode_rss_kib"], s["decode_rss_kib"]) for s in samples
                        )
                        if time_bin
                        else None,
                        "verified": True,
                        "base_sha256": identities["base"]["sha256"],
                        "target_sha256": identities[case]["sha256"],
                        "stored_artifacts": artifacts[0],
                        "trials": samples,
                    }
                )
            print(f"Verified {case}: {len(METHODS)} methods × {TRIALS} trials", file=sys.stderr)

    dependencies = tomllib.loads((ROOT / "Cargo.lock").read_text())["package"]
    return {
        "config": {
            "trials": TRIALS,
            "environment": {"RAYON_NUM_THREADS": env["RAYON_NUM_THREADS"]},
            "timing": "Median monotonic wall time for each invocation, including file I/O and launcher startup",
            "rss_kib": "Maximum GNU time %M across both phases and all trials"
            if time_bin
            else None,
            "time_bin": str(time_bin) if time_bin else None,
            "exclusive_flock": str(LOCK),
            "platform": platform.platform(),
            "python": platform.python_version(),
            "git_head": subprocess.check_output(
                ["git", "rev-parse", "HEAD"], cwd=ROOT, text=True
            ).strip(),
            "release_binaries": {path.name: file_info(path) for path in binaries},
            "cargo_lock_versions": {
                dep["name"]: dep["version"]
                for dep in dependencies
                if dep["name"] in {"fastcdc", "rayon", "zstd", "zstd-sys"}
            },
            "polymesh_points": {
                "format": "TLSPNT01",
                "zstd_level": 3,
                "block_points": 262_144,
                "pairing": "Computed during encode; temporary file excluded from stored bytes",
            },
            "fastcdc+zstd3": {
                "chunker": "FastCDC v2020",
                "single_chunk_threshold_bytes": 65_536,
                "min_bytes": 262_144,
                "avg_bytes": 1_048_576,
                "max_bytes": 4_194_304,
                "zstd_level": 3,
                "frame_policy": "Talos FsChunkStore: one-byte tag; raw fallback when zstd fails its size threshold",
                "stored_bytes": "Only newly stored .chk files and the canonical target Layout JSON",
                "timing": "Fresh base CAS populated outside timed target encode/decode for every trial",
            },
            "shuffle_controls": {
                "zstd_level": 3,
                "block_points": 262_144,
                "byte_lanes": 24,
                "format": "Size and BLAKE3 header, raw prefix/trailer, u32-length-prefixed zstd frames, BLAKE3 footer",
                "xor": "Bitwise XOR against same-index raw coordinate bytes; zero predictor beyond base end",
            },
        },
        "inputs": identities,
        "input_manifest": manifest,
        "rows": rows,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("input_root", type=Path)
    parser.add_argument("--bin-dir", type=Path, default=ROOT / "target/release/examples")
    parser.add_argument("--output", type=Path, default=ROOT / "research/results/geometry.json")
    parser.add_argument(
        "--time-bin",
        type=Path,
        default=shutil.which("time"),
        help="GNU time executable for per-process peak RSS",
    )
    args = parser.parse_args()
    binaries = tuple(args.bin_dir.resolve() / name for name in ("polymesh_points", "study_cdc"))
    for path in binaries:
        if not os.access(path, os.X_OK):
            parser.error(f"missing release example: {path}")
    for case in ("base", *CASES):
        path = args.input_root / case / "points"
        if not path.is_file():
            parser.error(f"missing input: {path}")
    result = run(args.input_root.resolve(), binaries, args.time_bin)
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(json.dumps(result, indent=2) + "\n")


if __name__ == "__main__":
    main()
