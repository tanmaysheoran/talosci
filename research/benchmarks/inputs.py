"""Derive the point-stream controls from AutoCFD-2 wW1A_WMRANS."""

import argparse
import hashlib
import json
import sys
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "scripts"))
from polymesh_points import open_points


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("out", type=Path)
    args = parser.parse_args()
    source = open_points(args.source)
    seed = 20261216
    rng = np.random.default_rng(seed)
    n = 131072
    sample = source[np.sort(rng.choice(len(source), n, replace=False))]
    header = (
        b"FoamFile\n{\n version 2.0;\n format binary;\n class vectorField;\n"
        b' arch "LSB;label=32;scalar=64";\n object points;\n}\n\n' + str(n).encode() + b"\n("
    )
    with args.source.open("rb") as f:
        manifest = {
            "seed": seed,
            "numpy": np.__version__,
            "source_points": len(source),
            "source_sha256": hashlib.file_digest(f, "sha256").hexdigest(),
            "count": n,
            "files": {},
        }

    def save(case, points):
        path = args.out / case / "points"
        path.parent.mkdir(parents=True, exist_ok=True)
        payload = header + points.astype("<f8").tobytes() + b")\n"
        path.write_bytes(payload)
        manifest["files"][case] = {
            "bytes": len(payload),
            "sha256": hashlib.sha256(payload).hexdigest(),
        }

    save("base", sample)
    local = sample.copy()
    nearest = np.argsort(np.sum((sample - sample[n // 2]) ** 2, axis=1), kind="stable")[: n // 64]
    local[nearest, 2] += 1e-5
    save("local", local)
    order = rng.permutation(n)
    for pct, case in [
        (1, "perm1"),
        (5, "perm5"),
        (10, "permuted10"),
        (25, "perm25"),
        (50, "perm50"),
        (75, "perm75"),
        (100, "permuted"),
    ]:
        selected = order[: n * pct // 100]
        changed = local.copy()
        changed[selected] = local[np.roll(selected, 1)]
        save(case, changed)
    save("unrelated", rng.uniform(sample.min(axis=0), sample.max(axis=0), size=sample.shape))
    (args.out / "inputs.json").write_text(json.dumps(manifest, indent=2) + "\n")


if __name__ == "__main__":
    main()
