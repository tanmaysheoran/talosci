#!/usr/bin/env python3
"""Compare the point sets of two OpenFOAM binary polyMesh `points` files.

By default, reports exact coordinate-bit matches and distances between unmatched points.
The hash check uses about 9 bytes per old point plus the unmatched points.
With --geometry, compares Euclidean distances in both directions against all reference points
and normalizes by local vertex spacing. By default, geometry indexes one block of up to a million
reference vertices at a time. --full-tree trades memory for speed by indexing one whole reference
at a time. Remaining working space scales with the number of queries. --focus bins
queries by distance to the nearest STL vertex. Needs NumPy and SciPy.
"""

from __future__ import annotations

import argparse
import gzip
import re
import sys
from itertools import pairwise
from pathlib import Path

import numpy as np
from polymesh_points import open_points
from scipy.spatial import cKDTree

U64 = np.uint64
CHUNK = 4_000_000
NEAREST_CAP = 20_000_000
TREE_BLOCK = 1_000_000
FULL_GEOMETRY_CAP = 1_000_000
RING_EDGES = [0.0, 0.01, 0.05, 0.1, 0.25, 0.5, 1.0, 2.0, 5.0, np.inf]
TOLERANCES = [1e-12, 1e-9, 1e-6, 1e-4, 1e-3, 1e-2]


def mix(x: np.ndarray) -> np.ndarray:
    x = x ^ (x >> U64(30))
    x *= U64(0xBF58476D1CE4E5B9)
    x ^= x >> U64(27)
    x *= U64(0x94D049BB133111EB)
    x ^= x >> U64(31)
    return x


def point_hash(points: np.ndarray) -> np.ndarray:
    """64-bit hash of each point's exact coordinate bits."""
    bits = np.ascontiguousarray(points).view(U64)
    return mix(bits[:, 0] ^ mix(bits[:, 1] ^ mix(bits[:, 2])))


def chunks(points: np.ndarray, size: int = CHUNK):
    for start in range(0, len(points), size):
        yield np.asarray(points[start : start + size])


def stl_vertices(path: Path) -> np.ndarray:
    with (gzip.open if path.suffix == ".gz" else open)(path, "rb") as stream:
        raw = stream.read()
    count = int.from_bytes(raw[80:84], "little") if len(raw) >= 84 else -1
    if count >= 0 and len(raw) == 84 + 50 * count:
        record = np.dtype([("normal", "<f4", 3), ("vertices", "<f4", (3, 3)), ("attr", "<u2")])
        return np.frombuffer(raw, record, count, 84)["vertices"].reshape(-1, 3).astype(np.float64)
    found = re.findall(rb"vertex\s+(\S+)\s+(\S+)\s+(\S+)", raw)
    return np.array(found, dtype="S").astype(np.float64).reshape(-1, 3)


def sample_points(points: np.ndarray, sample: int | None, rng: np.random.Generator) -> np.ndarray:
    """Uniformly sample vertex indices, sorting them only to improve file read locality."""
    if sample is None or sample >= len(points):
        return points
    indices = rng.choice(len(points), size=sample, replace=False, shuffle=False)
    indices.sort()
    return points[indices]


def reachable(tree: cKDTree, points: np.ndarray, best: np.ndarray) -> np.ndarray:
    """Keep points whose distance to the block's bounding box could improve the result."""
    gap = np.maximum(tree.mins - points, points - tree.maxes)
    return np.flatnonzero((best > 0) & (gap.max(axis=1) <= best))


def positive_distances(tree: cKDTree, vertices: np.ndarray, workers: int = 1) -> np.ndarray:
    """Get the nearest positive distance; zero means duplicates still hide it."""
    if np.all(tree.mins == tree.maxes):
        distances = np.linalg.norm(vertices - tree.mins, axis=1)
        distances[distances == 0] = np.inf
        return distances
    pair, _ = tree.query(vertices, k=2, workers=workers)
    return np.where(pair[:, 0] > 0, pair[:, 0], pair[:, 1])


def resolve_duplicate_spacing(
    tree: cKDTree, vertices: np.ndarray, spacing: np.ndarray, workers: int
) -> None:
    """Expand the neighbor search for ties, keeping temporary query arrays small."""
    for rank in (4, 8, 16, 32, 64, 128):
        pending = np.flatnonzero(spacing == 0)
        if not len(pending):
            break
        for batch in chunks(pending, 4096):
            neighbors, _ = tree.query(vertices[batch], k=rank, workers=workers)
            neighbors[neighbors == 0] = np.inf
            closest = neighbors.min(axis=1)
            found = np.isfinite(closest)
            spacing[batch[found]] = closest[found]


def blockwise_spacing(vertices: np.ndarray, reference: np.ndarray, block_size: int) -> np.ndarray:
    spacing = np.full(len(vertices), np.inf)
    for block in chunks(reference, block_size):
        tree = cKDTree(block)
        pending = reachable(tree, vertices, spacing)
        distances = positive_distances(tree, vertices[pending])
        coincident = distances == 0
        if coincident.any():
            # The block size caps the memory needed to sort and rebuild this tree.
            del tree
            tree = cKDTree(np.unique(block, axis=0))
            pair, _ = tree.query(vertices[pending[coincident]], k=[2])
            distances[coincident] = pair[:, 0]
        spacing[pending] = np.minimum(spacing[pending], distances)
        del tree
    return spacing


def geometry_distances(
    queries: np.ndarray,
    reference: np.ndarray,
    block_size: int = TREE_BLOCK,
    *,
    full_tree: bool = False,
) -> tuple[np.ndarray, np.ndarray]:
    """Return distance to the nearest reference vertex and its nearest positive spacing.

    Keep only one reference tree, reusing it for spacing if it covers the reference.
    Ties keep the first winning block; cKDTree picks ties within it.
    """
    distances = np.full(len(queries), np.inf)
    spacing = np.full_like(distances, np.inf)
    if not len(queries) or not len(reference):
        return distances, spacing

    single_tree = full_tree or len(reference) <= block_size
    workers = 2 if full_tree else 1
    leafsize = 48 if full_tree else 16
    nearest = np.empty_like(queries, dtype=np.float64)
    tree = None
    if full_tree:
        block_size = len(reference)
    for block in chunks(reference, block_size):
        tree = cKDTree(block, leafsize=leafsize)
        pending = reachable(tree, queries, distances)
        if np.all(tree.mins == tree.maxes):
            dist = np.linalg.norm(queries[pending] - block[0], axis=1)
            index = np.zeros(len(pending), dtype=np.intp)
        else:
            dist, index = tree.query(queries[pending], workers=workers)
        better = dist < distances[pending]
        distances[pending[better]] = dist[better]
        nearest[pending[better]] = block[index[better]]
        if not single_tree:
            tree = None

    located = np.flatnonzero(np.isfinite(distances))
    vertices, inverse = np.unique(nearest[located], axis=0, return_inverse=True)
    if tree is None:
        vertex_spacing = blockwise_spacing(vertices, reference, block_size)
    else:
        vertex_spacing = positive_distances(tree, vertices, workers)
        resolve_duplicate_spacing(tree, vertices, vertex_spacing, workers)
        del tree
        pending = vertex_spacing == 0
        if pending.any():
            vertex_spacing[pending] = blockwise_spacing(
                vertices[pending], reference, min(block_size, TREE_BLOCK)
            )

    spacing[located] = vertex_spacing[inverse]
    return distances, spacing


def geometry_row(label: str, distances: np.ndarray, spacing: np.ndarray) -> None:
    measured = np.isfinite(distances)
    valid = measured & np.isfinite(spacing) & (spacing > 0)
    relative = distances[valid] / spacing[valid]

    def quantiles(values):
        if not len(values):
            return "n/a", "n/a"
        return tuple(f"{q:.6g}" for q in np.percentile(values, [50, 90]))

    physical = quantiles(distances[measured])
    ratios = quantiles(relative)
    shares = [
        f"{(relative <= tol).mean():.2%}" if len(relative) else "n/a" for tol in (0.01, 0.10, 0.50)
    ]
    values = (*physical, *ratios, *shares)
    print(
        f"{label:>13} {len(distances):10,} {measured.sum():10,} {valid.sum():10,}"
        + "".join(f" {value:>11}" for value in values)
    )


def compare_geometry(
    old: np.ndarray,
    new: np.ndarray,
    sample: int | None,
    seed: int,
    focus: cKDTree | None,
    *,
    full_tree: bool,
) -> int:
    print(
        "d = distance to the nearest reference vertex (mesh units); "
        "h = its distance to the closest noncoincident vertex in that reference."
    )
    print("h is a proxy for mesh resolution, not cell size or evidence of true correspondence.")
    print("d/h and threshold shares use only valid h; zero distances are included.")
    if sample is not None:
        print(f"Uniform sampling without replacement: up to {sample:,} per direction; seed={seed}")
    if focus is not None:
        print(
            f"Focus distance is to the nearest STL vertex; part spans {focus.mins} to {focus.maxes}"
        )
        print("Focus bins use mesh units (0–0.05 is 0–5 cm for metre-based meshes).")

    directions = (("old -> new", old, new), ("new -> old", new, old))
    seeds = np.random.SeedSequence(seed).spawn(2)
    for (label, source, reference), child_seed in zip(directions, seeds):
        queries = sample_points(source, sample, np.random.default_rng(child_seed))
        print(
            f"\n{label}: {len(queries):,} of {len(source):,} queries; "
            f"{len(reference):,} reference vertices"
        )
        distances, spacing = geometry_distances(queries, reference, full_tree=full_tree)
        print(
            "    focus bin    queries   finite d    valid h"
            "    median d       p90 d  median d/h     p90 d/h"
            "     <=1% h    <=10% h    <=50% h"
        )
        geometry_row("overall", distances, spacing)
        if focus is not None:
            gap, _ = focus.query(queries, distance_upper_bound=RING_EDGES[-2])
            close = gap < 0.05
            geometry_row("0 to 0.05", distances[close], spacing[close])
            for a, b in pairwise(RING_EDGES):
                ring = (a <= gap) & (gap < b) if np.isfinite(b) else a <= gap
                geometry_row(f"{a:g} to {b:g}", distances[ring], spacing[ring])
    return 0


def lookup(sorted_hashes: np.ndarray, hashes: np.ndarray) -> tuple[np.ndarray, np.ndarray]:
    pos = np.minimum(np.searchsorted(sorted_hashes, hashes), len(sorted_hashes) - 1)
    return pos, sorted_hashes[pos] == hashes


def collect(store: list[np.ndarray] | None, points: np.ndarray) -> list[np.ndarray] | None:
    """Keep unmatched points, giving up once there are too many for the nearest-point step."""
    if store is None:
        return None
    store.append(points)
    return store if sum(map(len, store)) <= NEAREST_CAP else None


def compare_hashes(old: np.memmap, new: np.memmap, focus: cKDTree | None) -> int:
    if not len(old) or not len(new):
        raise ValueError("hash comparison requires two nonempty point files")
    old_hashes = np.empty(len(old), dtype=U64)
    for i, c in enumerate(chunks(old)):
        old_hashes[i * CHUNK : i * CHUNK + len(c)] = point_hash(c)
    old_hashes.sort()
    hit = np.zeros(len(old_hashes), dtype=bool)

    ring_total = np.zeros(len(RING_EDGES) - 1, dtype=np.int64)
    ring_same = np.zeros_like(ring_total)
    lo, hi = np.full(3, np.inf), np.full(3, -np.inf)
    same_index = same = 0
    new_rest: list[np.ndarray] | None = []
    for i, c in enumerate(chunks(new)):
        hashes = point_hash(c)
        pos, found = lookup(old_hashes, hashes)
        hit[pos[found]] = True
        same += int(found.sum())
        overlap = old[i * CHUNK : i * CHUNK + len(c)]
        same_index += int((point_hash(overlap) == hashes[: len(overlap)]).sum())
        lo, hi = np.minimum(lo, c.min(axis=0)), np.maximum(hi, c.max(axis=0))
        if focus:
            gap, _ = focus.query(c, distance_upper_bound=RING_EDGES[-2])
            ring = np.searchsorted(RING_EDGES[1:-1], gap, side="right")
            ring_total += np.bincount(ring, minlength=len(ring_total))
            ring_same += np.bincount(ring[found], minlength=len(ring_total))
        new_rest = collect(new_rest, c[~found])

    print(f"new mesh bounding box: {lo} to {hi}")
    print(f"bit-identical to some old point: {same:,} ({same / len(new):.4%})")
    print(f"bit-identical at the same index:  {same_index:,} ({same_index / len(new):.4%})")
    if focus:
        print(f"focus part spans {focus.mins} to {focus.maxes}")
        print("distance from focus part     new points   bit-identical")
        for a, b, total, kept in zip(RING_EDGES, RING_EDGES[1:], ring_total, ring_same):
            if total:
                print(f"  {a:5g} to {b:<5g} {total:17,}   {kept / total:12.4%}")

    # Coincident old points share a hash, and lookup always lands on the first of them.
    old_rest: list[np.ndarray] | None = []
    old_unmatched = 0
    for c in chunks(old):
        pos, _ = lookup(old_hashes, point_hash(c))
        old_unmatched += int((~hit[pos]).sum())
        old_rest = collect(old_rest, c[~hit[pos]])
    print(f"unmatched: {len(new) - same:,} new points, {old_unmatched:,} old points")
    if same == len(new) or not old_unmatched:
        return 0
    if new_rest is None or old_rest is None:
        print("too many unmatched points for the nearest-point step; skipped")
        return 0
    old_points, new_points = np.concatenate(old_rest), np.concatenate(new_rest)
    print(f"unmatched new points span {new_points.min(axis=0)} to {new_points.max(axis=0)}")
    dist, _ = cKDTree(old_points).query(new_points)
    print("unmatched new points, distance to the nearest unmatched old point:")
    for tol in TOLERANCES:
        print(f"  within {tol:g}: {(dist <= tol).mean():.4%}")
    quantiles = np.percentile(dist, [50, 90, 99, 100])
    print("  median, p90, p99, max: " + ", ".join(f"{q:.3g}" for q in quantiles))
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("old", type=Path, help="points file of the old mesh")
    parser.add_argument("new", type=Path, help="points file of the new mesh")
    parser.add_argument("--focus", type=Path, help="STL (optionally .gz) of the changed part")
    parser.add_argument(
        "--geometry", action="store_true", help="run bidirectional geometry instead of hashing"
    )
    parser.add_argument(
        "--sample",
        type=int,
        help=f"max queries per direction; omit to use all points up to {FULL_GEOMETRY_CAP:,}",
    )
    parser.add_argument("--seed", type=int, help="geometry sampling seed (default: 0)")
    parser.add_argument(
        "--full-tree",
        action="store_true",
        help="use one whole reference tree per direction in geometry mode (uses more memory)",
    )
    args = parser.parse_args()
    if not args.geometry and (args.sample is not None or args.seed is not None or args.full_tree):
        parser.error("--sample, --seed and --full-tree require --geometry")
    if args.sample is not None and args.sample < 1:
        parser.error("--sample must be positive")
    if args.seed is not None and args.seed < 0:
        parser.error("--seed must be nonnegative")

    try:
        old, new = open_points(args.old), open_points(args.new)
        if args.geometry and args.sample is None and max(len(old), len(new)) > FULL_GEOMETRY_CAP:
            parser.error(f"meshes above {FULL_GEOMETRY_CAP:,} vertices require --sample")
        focus = None
        if args.focus:
            vertices = stl_vertices(args.focus)
            if not len(vertices):
                raise ValueError(f"{args.focus}: no STL vertices found")
            focus = cKDTree(vertices)
        print(f"old: {len(old):,} points   new: {len(new):,} points")
        if args.geometry:
            return compare_geometry(
                old, new, args.sample, args.seed or 0, focus, full_tree=args.full_tree
            )
        return compare_hashes(old, new, focus)
    except (OSError, ValueError) as exc:
        parser.error(str(exc))


if __name__ == "__main__":
    sys.exit(main())
