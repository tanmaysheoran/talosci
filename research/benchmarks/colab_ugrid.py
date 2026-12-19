"""Run the public v5 CPU trials or an uploaded CUDA experiment on Colab."""

import hashlib
import json
import os
import platform
import subprocess
import sys
import tempfile
import zipfile
from pathlib import Path
from statistics import median
from time import perf_counter


def benchmark(work: Path) -> dict:
    repo = work / "talosci"
    corpus = work / "corpus"
    output = work / "ugrid.json"
    packages = work / "packages"
    env = os.environ | {"PYTHONPATH": str(packages), "RAYON_NUM_THREADS": "4"}

    def run(*args, cwd=repo):
        # Jupyter's stderr may not have a file descriptor. Forward build logs
        # through Python and reserve stdout for the JSON returned by `colab run`.
        with subprocess.Popen(
            args, cwd=cwd, env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True
        ) as proc:
            for line in proc.stdout:
                print(line, end="", file=sys.stderr, flush=True)
            if proc.wait():
                raise subprocess.CalledProcessError(proc.returncode, args)

    started = perf_counter()
    snapshot = os.environ.get("TALOS_GPU_SOURCE")
    large = snapshot and os.environ.get("TALOS_GPU_INPUTS") == "--large"
    polymesh = snapshot and os.environ.get("TALOS_GPU_INPUTS") == "--polymesh"
    if snapshot:
        with zipfile.ZipFile(snapshot) as archive:
            archive.extractall(repo)
        codec = "polymesh" if polymesh else "ugrid"
        library = work / f"libtalos_{codec}.so"
        gpu = subprocess.check_output(
            ["nvidia-smi", "--query-gpu=name,driver_version,memory.total", "--format=csv,noheader"],
            text=True,
        ).strip()
        print(gpu, file=sys.stderr)
        run(
            "nvcc",
            "-O3",
            "-std=c++17",
            "-arch=native",
            "--fmad=false",
            "--shared",
            "-Xcompiler",
            "-fPIC",
            f"crates/talos-core/cuda/{codec}.cu",
            *(
                ["crates/talos-core/cuda/quads.cu", "crates/talos-core/cuda/replay.cu"]
                if polymesh
                else []
            ),
            "-o",
            library,
        )
        device = {
            "gpu": gpu,
            "nvcc": subprocess.check_output(["nvcc", "--version"], text=True).strip(),
            "cpu_affinity_count": len(os.sched_getaffinity(0)),
            "source_zip_sha256": hashlib.sha256(Path(snapshot).read_bytes()).hexdigest(),
        }
        if polymesh:
            run(sys.executable, "-m", "pip", "install", "--target", packages, "puccinialin==0.1.15")
            run(sys.executable, "research/benchmarks/polymesh_gpu.py", work, library, output)
            return {**device, "benchmark": json.loads(output.read_text())}
        run(sys.executable, "research/benchmarks/check_ugrid_cuda.py", library)
    else:
        run(
            "git",
            "clone",
            "--depth",
            "1",
            "--branch",
            "research-v5",
            "https://github.com/tanmaysheoran/talosci.git",
            repo,
            cwd=work,
        )
    if not large:
        run(
            sys.executable,
            "scripts/fetch-corpus.py",
            "--dir",
            corpus,
            "--set",
            "nasa-tmr-3d-bump-ugrid",
        )
    # Maturin's isolated build can bootstrap Rust when the VM lacks Cargo.
    run(
        sys.executable,
        "-m",
        "pip",
        "install",
        "--target",
        packages,
        "--no-deps",
        "--config-settings=maturin.build-args=--locked",
        ".",
    )
    (native,) = (packages / "talos_ci").glob("_native*.so")
    setup_seconds = perf_counter() - started
    metadata = {
        "setup_seconds": round(setup_seconds, 3),
        "python": platform.python_version(),
        "native_sha256": hashlib.sha256(native.read_bytes()).hexdigest(),
        "cpu_affinity_count": len(os.sched_getaffinity(0)),
    }
    if snapshot:
        run(
            sys.executable,
            "research/benchmarks/ugrid_gpu.py",
            corpus,
            output,
            "--library",
            library,
            "--scratch",
            work,
            "--repeats",
            "3",
            *(["--large"] if large else []),
        )
        return {
            **metadata,
            **device,
            "benchmark": json.loads(output.read_text()),
        }
    run(sys.executable, "research/benchmarks/ugrid.py", corpus, output, "--scratch", work)

    trials = json.loads(output.read_text())
    fine = max(trials.values(), key=lambda grid: grid["original"]["bytes"])
    medians = {}
    for codec in ("raw-cdc", "ugrid-v1"):
        medians[codec] = {
            workers: {
                op: round(1000 * median(t[op] for t in fine[codec] if t["threads"] == workers), 3)
                for op in ("add", "restore")
            }
            for workers in (1, 4)
        }
    return {
        "revision": subprocess.check_output(
            ["git", "rev-parse", "HEAD"], cwd=repo, text=True
        ).strip(),
        **metadata,
        "fine_grid_median_ms": medians,
        "trials": trials,
    }


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(dir="/content" if Path("/content").is_dir() else None) as tmp:
        print(json.dumps(benchmark(Path(tmp)), indent=2))
