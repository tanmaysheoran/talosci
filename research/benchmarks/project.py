"""Side projection of the DrivAer 2b volume mesh, colored by reciprocal membership."""

import argparse
import hashlib
import sys
from pathlib import Path

import numpy as np
from PIL import Image

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "scripts"))
from polymesh_points import open_points


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ["points", "map", "output"]:
        parser.add_argument(name, type=Path)
    args = parser.parse_args()
    points = open_points(args.points)
    with args.map.open("rb") as stream:
        if (
            hashlib.file_digest(stream, "sha256").hexdigest()
            != "b47c912586bb0accce21e01e82a87f5a4d765a2adeaa36eadd9a8d7bfb049ed8"
        ):
            raise ValueError("Expected AutoCFD5 coarse 2b to 2a pairing")
    labels = np.memmap(args.map, dtype="<u4", mode="r", shape=(len(points),))
    counts = np.zeros((2, 720, 2040), dtype=np.uint32)
    for start in range(0, len(points), 500000):
        group = slice(start, start + 500000)
        x, y, z = points[group].T
        keep = (abs(y) <= 1.1) & (x >= -1.6) & (x < 4.4) & (z > 1.65 - 720 / 340) & (z <= 1.65)
        ix = np.floor((x[keep] + 1.6) * 340).astype(int).clip(0, 2039)
        iz = np.floor((1.65 - z[keep]) * 340).astype(int).clip(0, 719)
        np.add.at(counts, ((labels[group][keep] == 0xFFFFFFFF).astype(int), iz, ix), 1)
    blue, orange = (np.log1p(counts) / np.log(301)).clip(0, 1)[..., None]
    intensity = np.array([7, 8, 11]) + blue * [155, 200, 245]
    weight = (orange * 1.6).clip(0, 1)
    rgb = intensity * (1 - weight) + weight * [255, 155, 64]
    args.output.parent.mkdir(exist_ok=True, parents=True)
    Image.fromarray(rgb.clip(0, 255).astype("uint8")).save(args.output, quality=94)


if __name__ == "__main__":
    main()
