#!/usr/bin/env python3
"""Pair reciprocal unique nearest points in two binary OpenFOAM points files."""

from __future__ import annotations

import argparse
import hashlib
import os
import tempfile
from dataclasses import dataclass
from pathlib import Path
from time import perf_counter

import numpy as np
from polymesh_points import open_points
from scipy.spatial import cKDTree

UNPAIRED = 0xFFFFFFFF
THRESHOLDS = ((1e-6, "1 µm"), (1e-5, "10 µm"), (1e-4, "100 µm"), (1e-3, "1 mm"))


@dataclass
class Direction:
    name: str
    ties: int = 0
    missing: int = 0

    def report(self, count: int) -> None:
        unique = count - self.ties - self.missing
        print(
            f"{self.name}: {unique:,} unique nearest, {self.ties:,} ambiguous ties, "
            f"{self.missing:,} no finite nearest",
            flush=True,
        )


def validate(points: np.ndarray, path: Path, block_points: int) -> None:
    if len(points) > UNPAIRED:
        raise ValueError(f"{path}: point count exceeds the uint32 label range")
    for start in range(0, len(points), block_points):
        finite = np.isfinite(points[start : start + block_points]).all(axis=1)
        if not finite.all():
            first = start + int(np.flatnonzero(~finite)[0])
            raise ValueError(f"{path}: point {first:,} has nonfinite coordinates")


def unique_nearest(reference, queries, direction: Direction, block_points: int, workers: int):
    """Yield query labels, reference labels and distances for strict nearest winners."""
    start_time = perf_counter()
    tree = cKDTree(reference, leafsize=32, copy_data=False)
    if len(reference) and not np.shares_memory(tree.data, reference):
        raise ValueError("cKDTree could not share the reference mmap")
    print(f"{direction.name}: tree built in {perf_counter() - start_time:.2f} s", flush=True)
    query_start = perf_counter()
    for start in range(0, len(queries), block_points):
        distances, labels = tree.query(queries[start : start + block_points], k=2, workers=workers)
        first, second = distances.T
        nearest = labels[:, 0]
        finite = np.isfinite(first) & (nearest < len(reference))
        ties = finite & (first == second)
        direction.ties += int(ties.sum())
        direction.missing += len(first) - int(finite.sum())
        unique = np.flatnonzero(finite & (first < second))
        yield start + unique, nearest[unique], first[unique]
    print(f"{direction.name}: queried in {perf_counter() - query_start:.2f} s", flush=True)
    direction.report(len(queries))


def pair(base_path: Path, target_path: Path, output: Path, block_points: int, workers: int) -> None:
    start_time = perf_counter()
    if os.path.lexists(output):
        raise FileExistsError(f"output already exists: {output}")
    base = open_points(base_path)
    target = open_points(target_path)
    validate(base, base_path, block_points)
    validate(target, target_path, block_points)
    print(f"Base: {len(base):,} points; target: {len(target):,} points", flush=True)

    forward = np.full(len(target), UNPAIRED, dtype="<u4")
    for target_ids, base_ids, _ in unique_nearest(
        base, target, Direction("target → base"), block_points, workers
    ):
        forward[target_ids] = base_ids

    # The first tree has been released. A target can only pass a reverse check at
    # the one base label recorded above, so confirmed matches are strictly injective.
    confirmed = np.zeros(len(target), dtype=bool)
    within = [0] * len(THRESHOLDS)
    for base_ids, target_ids, distances in unique_nearest(
        target, base, Direction("base → target"), block_points, workers
    ):
        reciprocal = forward[target_ids] == base_ids
        confirmed[target_ids[reciprocal]] = True
        matched_distances = distances[reciprocal]
        for i, (threshold, _) in enumerate(THRESHOLDS):
            within[i] += int(np.count_nonzero(matched_distances <= threshold))

    digest = hashlib.sha256()
    with tempfile.TemporaryDirectory(dir=output.parent) as directory:
        staging = Path(directory) / "map.u32"
        with staging.open("wb") as stream:
            for start in range(0, len(target), block_points):
                end = start + block_points
                block = np.where(confirmed[start:end], forward[start:end], UNPAIRED)
                data = block.astype("<u4", copy=False).tobytes()
                stream.write(data)
                digest.update(data)
        # Publish the complete map without replacing a concurrent writer's output.
        os.link(staging, output)

    matched = int(np.count_nonzero(confirmed))
    print(f"Reciprocal pairs: {matched:,}")
    for label, count in (("Base", len(base)), ("Target", len(target))):
        proportion = f"{matched / count:.4%}" if count else "n/a"
        print(f"{label} matched: {matched:,}/{count:,} ({proportion})")
    for count, (_, label) in zip(within, THRESHOLDS):
        proportion = f"{count / matched:.4%}" if matched else "n/a"
        print(f"Distance ≤ {label}: {count:,}/{matched:,} ({proportion}; assuming mesh units m)")
    print(f"Map: {output} ({len(target) * 4:,} bytes), SHA-256 {digest.hexdigest()}")
    print(f"Elapsed: {perf_counter() - start_time:.2f} s")


def main() -> None:
    parser = argparse.ArgumentParser(
        description=__doc__,
        epilog="The map is a geometric hypothesis, not proof of point lineage.",
    )
    parser.add_argument("base_points", type=Path)
    parser.add_argument("target_points", type=Path)
    parser.add_argument(
        "output", type=Path, help="flat target-order <u4 base labels; 0xFFFFFFFF unpaired"
    )
    parser.add_argument("--workers", type=int, default=1, help="SciPy query workers (-1 for all)")
    parser.add_argument("--block-points", type=int, default=262_144, help="query points per block")
    args = parser.parse_args()
    if args.workers != -1 and args.workers < 1:
        parser.error("--workers must be positive or -1")
    if args.block_points < 1:
        parser.error("--block-points must be positive")
    try:
        pair(args.base_points, args.target_points, args.output, args.block_points, args.workers)
    except (OSError, ValueError) as exc:
        parser.exit(1, f"{parser.prog}: {exc}\n")


if __name__ == "__main__":
    main()
