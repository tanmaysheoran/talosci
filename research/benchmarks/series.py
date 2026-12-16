"""Storage-only sweep: increasingly widespread perturbations, same anchor and permutation."""

import argparse
import hashlib
import json
import os
import subprocess
import sys
import tempfile
from pathlib import Path

import numpy as np

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts"))
from polymesh_points import open_points


def snapshot(path):
    data = subprocess.check_output(["zstd", "--single-thread", "-q", "-3", "-c", path])
    if subprocess.check_output(["zstd", "-dq", "-c"], input=data) != path.read_bytes():
        raise ValueError("snapshot round trip failed")
    return len(data)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("base", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    os.environ["RAYON_NUM_THREADS"] = "1"
    exe = ROOT / "target/release/examples/polymesh_points"
    points = open_points(args.base)
    seed = 244
    rng = np.random.default_rng(seed)
    n = len(points)
    order = rng.permutation(n)
    moved = rng.permutation(n)
    noise = rng.uniform(-1e-4, 1e-4, points.shape)
    base = args.base.read_bytes()
    rows = []
    for pct in (0, 1, 5, 10, 25, 50, 75, 100):
        revised = points.copy()
        ids = moved[: n * pct // 100]
        revised[ids] += noise[ids]
        payload = (
            base[: points.offset] + revised[order].tobytes() + base[points.offset + points.nbytes :]
        )
        with tempfile.TemporaryDirectory() as tmp:
            target, patch, pairing, restored = (
                Path(tmp) / x for x in ("points", "delta", "map", "out")
            )
            target.write_bytes(payload)
            subprocess.run([exe, "encode", args.base, target, patch, pairing, tmp], check=True)
            subprocess.run([exe, "decode", args.base, patch, restored], check=True)
            if restored.read_bytes() != payload:
                raise ValueError("delta round trip failed")
            rows.append(
                {
                    "percent": pct,
                    "moved": len(ids),
                    "sha256": hashlib.sha256(payload).hexdigest(),
                    "geometry": patch.stat().st_size,
                    "zstd3": snapshot(target),
                    "verified": True,
                }
            )
    args.output.parent.mkdir(exist_ok=True, parents=True)
    args.output.write_text(
        json.dumps({"seed": seed, "base_zstd3": snapshot(args.base), "rows": rows}, indent=2) + "\n"
    )


if __name__ == "__main__":
    main()
