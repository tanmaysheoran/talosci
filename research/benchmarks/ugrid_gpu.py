"""Time CPU and CUDA ugrid-v1 add and checkout on the selected benchmark inputs.

Each backend runs in its own process per dataset: one cold trial, then --repeats warm
trials, each in a fresh offline repository. Trace all GPU runs so a failed launch or
silent fallback cannot masquerade as CUDA performance.
"""

import argparse
import json
import os
import struct
import subprocess
import sys
import tempfile
from pathlib import Path
from statistics import median

from formats import unpack
from geometry import file_info
from ugrid import trial
from workflows import read

FIELDS = ("points", "triangles", "quads", "tetrahedra", "pyramids", "prisms", "hexahedra")
HEX_COPIES = 16
TRACE = "talos-ugrid-cuda"
FALLBACK = f"{TRACE}: fallback"
OPS = {"add_ms": "add", "checkout_ms": "restore"}
STORED = ("layout", "frames", "chunks", "layout_bytes", "framed_bytes", "first_reference_bytes")


def counts(path):
    order = "<" if path.name.endswith(".lb8.ugrid") else ">"
    with path.open("rb") as source:
        return dict(zip(FIELDS, struct.unpack(f"{order}7I", source.read(28))))


def synthetic(model, output):
    """SYNTHETIC: other sections unchanged, HEX_COPIES copies of the hexahedra. Copy k is
    rotated by k records: plain copies would repeat half of the 1 MiB codec blocks, and a
    repeated chunk skips compression."""
    grid = counts(model)
    data = model.read_bytes()
    body = 28 + grid["points"] * 24 + grid["quads"] * 20
    hexes = data[body:]
    if len(hexes) != 32 * grid["hexahedra"]:
        raise ValueError("Expected the pinned double-precision hexahedral grid")
    header = grid | {"hexahedra": grid["hexahedra"] * HEX_COPIES}
    with output.open("xb") as out:
        out.write(struct.pack(">7I", *header.values()) + data[28:body])
        for k in range(HEX_COPIES):
            out.write(hexes[32 * k :])
            out.write(hexes[: 32 * k])


def child(model, trials):
    runs = []
    for _ in range(trials):
        with tempfile.TemporaryDirectory(dir=model.parent) as tmp:
            runs.append(trial(model, Path(tmp), "ugrid-v1"))
    print(json.dumps(runs))


def run(model, trials, env, forbidden):
    proc = subprocess.run(
        [sys.executable, Path(__file__).resolve(), "--child", model, str(trials)],
        check=False,
        env=env,
        capture_output=True,
        text=True,
    )
    if proc.returncode or forbidden in proc.stderr:
        raise RuntimeError(f"{model.name}: failed or found {forbidden!r}\n{proc.stderr}")
    return json.loads(proc.stdout), proc.stderr


def summary(runs):
    cold, *warm = ({k: round(1000 * r[v], 3) for k, v in OPS.items()} for r in runs)
    return {
        "cold": cold,
        "warm": warm,
        "warm_count": len(warm),
        "warm_median": {k: round(median(t[k] for t in warm), 3) for k in OPS},
    }


def small_inputs(corpus, work):
    spec = read("datasets/scale")["datasets"]["tmr_bump_points"]["target"]
    archive = corpus / "scale" / spec["filename"]
    if file_info(archive) != spec["identity"]:
        raise ValueError(f"Wrong ZIP: {archive}")
    fine = unpack(archive, work)
    if file_info(fine) != spec["observed"]["ugrid_input"]:
        raise ValueError(f"Wrong member: {fine}")
    yield (
        "nasa_fine",
        fine,
        {
            "synthetic": False,
            "source": spec["url"],
            "archive": {"file": spec["filename"], **spec["identity"]},
        },
    )
    big = fine.with_name(f"synthetic-hex{HEX_COPIES}-{fine.name}")
    synthetic(fine, big)
    yield (
        f"synthetic_hex{HEX_COPIES}",
        big,
        {
            "synthetic": True,
            "derived_from": "nasa_fine",
            "derivation": f"{HEX_COPIES} copies of the hexahedra, copy k rotated by k "
            "records, count corrected; other sections unchanged",
        },
    )


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("corpus", type=Path)
    cli.add_argument("output", type=Path)
    cli.add_argument("--library", type=Path, required=True, help="absolute CUDA plugin path")
    cli.add_argument("--scratch", type=Path, required=True)
    cli.add_argument("--repeats", type=int, default=3, help="warm trials after the cold one")
    cli.add_argument("--large", action="store_true", help="NASA grid33 variants and DrivAer XYZ")
    args = cli.parse_args()
    if not (args.library.is_absolute() and args.library.is_file()):
        cli.error("--library must be the absolute path of an existing file")
    if args.repeats < 1:
        cli.error("--repeats must be at least 1")
    cpu = {k: v for k, v in os.environ.items() if not k.startswith("TALOS_UGRID_CUDA")}
    gpu = cpu | {"TALOS_UGRID_CUDA": str(args.library), "TALOS_UGRID_CUDA_TRACE": "1"}
    if args.large:
        from ugrid_large import large_inputs as inputs
    else:
        inputs = small_inputs
    report = {
        "codec": "ugrid-v1",
        "units": {"time": "milliseconds", "size": "bytes"},
        "timing": "Wall time of repo.add, and of repo.checkout after commit and GC. The first "
        "trial in each process is cold, including CUDA setup on GPU. Includes GPU trace writes.",
        "verification": "Fresh offline repository, byte comparison and mesh verify per trial. "
        "Same layout and frame hashes across CPU and GPU. Reject any GPU fallback.",
        "rayon_threads": os.environ.get("RAYON_NUM_THREADS"),
        "library": file_info(args.library),
        "datasets": {},
    }
    with tempfile.TemporaryDirectory(dir=args.scratch.resolve()) as tmp:
        for name, model, meta in inputs(args.corpus, Path(tmp)):
            original = file_info(model)
            cpu_runs, _ = run(model, 1 + args.repeats, cpu, TRACE)
            gpu_runs, log = run(model, 1 + args.repeats, gpu, FALLBACK)
            calls = {op: log.splitlines().count(f"{TRACE}: {op}") for op in ("encode", "decode")}
            # Add prices and writes every block, checkout and mesh_verify each decode it.
            if set(calls.values()) != {2 * sum(r["blocks"] for r in gpu_runs)}:
                raise RuntimeError(f"{name}: incomplete CUDA trace: {calls}")
            if file_info(model) != original:
                raise ValueError(f"{name}: benchmark modified original bytes")
            stored = {k: cpu_runs[0][k] for k in STORED}
            if any({k: r[k] for k in STORED} != stored for r in cpu_runs + gpu_runs):
                raise ValueError(f"{name}: CPU and GPU stored different layouts or frames")
            cpu_t, gpu_t = summary(cpu_runs), summary(gpu_runs)
            report["datasets"][name] = {
                **meta,
                "file": model.name,
                **original,
                "grid": counts(model),
                "stored": stored,
                "gpu_block_calls": calls,
                "cpu": cpu_t,
                "gpu": gpu_t,
                "speedup_cpu_over_gpu": {
                    k: round(cpu_t["warm_median"][k] / gpu_t["warm_median"][k], 3) for k in OPS
                },
            }
            print(name, cpu_t["warm_median"], gpu_t["warm_median"], file=sys.stderr, flush=True)
    args.output.write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    if sys.argv[1:2] == ["--child"]:
        child(Path(sys.argv[2]), int(sys.argv[3]))
    else:
        main()
