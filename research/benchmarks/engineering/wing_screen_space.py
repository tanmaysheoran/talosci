"""Offline orthographic silhouette comparison of native STL preview geometry."""

import argparse
import hashlib
import itertools
import json
import math
import resource
import struct
import time
from pathlib import Path

import numpy as np
from scipy import ndimage
from talos_ci import _native

WIDTH, HEIGHT, SAMPLES = 1280, 720, 2
VIEWS = {
    "plan": ((0, 1, 0), (1, 0, 0)),
    "oblique": (
        (-1 / math.sqrt(6), 2 / math.sqrt(6), -1 / math.sqrt(6)),
        (-1 / math.sqrt(2), 0, 1 / math.sqrt(2)),
    ),
}


def rasterize(triangle_batches):
    width, height = WIDTH * SAMPLES, HEIGHT * SAMPLES
    covered = np.zeros((height, width), dtype=bool)
    for triangles in triangle_batches:
        t = triangles * SAMPLES - 0.5
        lower = np.maximum(np.ceil(t.min(axis=1)).astype(int), (0, 0))
        upper = np.minimum(np.floor(t.max(axis=1)).astype(int), (width - 1, height - 1))
        nx, ny = np.maximum(upper - lower + 1, 0).T
        cumulative = np.r_[0, np.cumsum(nx * ny)]
        start = 0
        while start < len(t):
            end = np.searchsorted(cumulative, cumulative[start] + 200_000, side="right") - 1
            end = min(len(t), max(start + 1, end))
            total = cumulative[end] - cumulative[start]
            if total:
                ids = np.repeat(np.arange(start, end), np.diff(cumulative[start : end + 1]))
                offset = np.arange(total) - (cumulative[ids] - cumulative[start])
                x = lower[ids, 0] + offset % nx[ids]
                y = lower[ids, 1] + offset // nx[ids]
                a, b, c = t[ids].transpose(1, 0, 2)

                def cross(first, second, px, py):
                    dx, dy = (second - first).T
                    return dx * (py - first[:, 1]) - dy * (px - first[:, 0])

                orientation = cross(a, b, *c.T)
                sign = np.sign(orientation)
                inside = (np.abs(orientation) > 1e-9) & (
                    (sign * cross(a, b, x, y) >= -1e-9)
                    & (sign * cross(b, c, x, y) >= -1e-9)
                    & (sign * cross(c, a, x, y) >= -1e-9)
                )
                covered[y[inside], x[inside]] = True
            start = end
    return covered


def metrics(reference, preview):
    ref_edge = reference & ~ndimage.binary_erosion(reference)
    pre_edge = preview & ~ndimage.binary_erosion(preview)
    ref_to_pre = ndimage.distance_transform_edt(~pre_edge)[ref_edge] / SAMPLES
    pre_to_ref = ndimage.distance_transform_edt(~ref_edge)[pre_edge] / SAMPLES
    distances = np.r_[ref_to_pre, pre_to_ref]
    missing = np.count_nonzero(reference & ~preview)
    added = np.count_nonzero(preview & ~reference)
    changed = (reference ^ preview).reshape(HEIGHT, SAMPLES, WIDTH, SAMPLES)
    return {
        "reference_covered_samples": int(reference.sum()),
        "samples_added": int(added),
        "samples_missing": int(missing),
        "parent_pixels_with_changed_samples": int(changed.any(axis=(1, 3)).sum()),
        "sample_iou": float((reference & preview).sum() / (reference | preview).sum()),
        "contour_distance_px": {
            "p95": float(np.percentile(distances, 95)),
            "p99": float(np.percentile(distances, 99)),
            "ref_to_preview_max": float(ref_to_pre.max()),
            "preview_to_ref_max": float(pre_to_ref.max()),
        },
    }


def preview_arrays(data, budget):
    payload = _native.preview_stl(data, budget).to_bytes()
    size = struct.unpack_from("<I", payload)[0]
    metadata = json.loads(payload[4 : 4 + size])
    assert metadata["schema"] == "talos.mesh-preview.v1"
    assert metadata["decimated"] and metadata["original_triangle_count"] == 996_996
    face_count = metadata["preview_triangle_count"]
    assert 0 < face_count <= budget
    start = (4 + size + 3) & ~3
    components = metadata["vertex_count"] * 3
    positions = np.frombuffer(payload, "<f4", components, start).reshape(-1, 3)
    indices = np.frombuffer(payload, "<u4", 3 * face_count, start + 8 * components).reshape(-1, 3)
    return positions, indices, face_count


def self_check():
    square = np.array([[(10, 10), (11, 10), (11, 11)], [(10, 10), (11, 11), (10, 11)]])
    for faces in (square, square[:, ::-1]):
        actual = rasterize([faces])
        assert actual.sum() == 4 and actual[20:22, 20:22].all()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("stl", type=Path)
    if not __debug__:
        parser.error("Run with assertions enabled.")
    args = parser.parse_args()
    started = time.monotonic()
    if args.stl.is_symlink() or not args.stl.is_file() or args.stl.stat().st_size != 49_849_884:
        parser.error("Expected the 996,996-triangle wing as a regular binary STL.")
    data = args.stl.read_bytes()
    digest = hashlib.sha256(data).hexdigest()
    report = Path(__file__).parent / "results" / "progressive-wing.json"
    benchmark = json.loads(report.read_bytes())
    if digest != benchmark["sha256"]:
        parser.error("Wing SHA-256 does not match the pinned source.")
    count = struct.unpack_from("<I", data, 80)[0]
    assert count == benchmark["source"]["faces"] == 996_996
    assert len(data) == 84 + 50 * count
    records = np.dtype(
        {"names": ["xyz"], "formats": [("<f4", (3, 3))], "offsets": [12], "itemsize": 50}
    )
    stl = np.frombuffer(data, dtype=records, offset=84)["xyz"]
    lo = stl.min(axis=(0, 1))
    hi = stl.max(axis=(0, 1))
    corners = np.array(list(itertools.product(*zip(lo, hi))))
    self_check()

    cameras = {}
    refs = {}
    for name, axes in VIEWS.items():
        basis = np.asarray(axes).T
        extent = corners @ basis
        minimum, maximum = extent.min(axis=0), extent.max(axis=0)
        scale = float(np.min(0.90 * np.array([WIDTH, HEIGHT]) / (maximum - minimum)))
        offset = np.array([WIDTH, HEIGHT]) * 0.5 - (minimum + maximum) * 0.5 * scale
        cameras[name] = (basis, scale, offset)
        refs[name] = rasterize(
            stl[i : i + 8192] @ basis * scale + offset for i in range(0, count, 8192)
        )

    results = []
    for budget in (50_000, 250_000):
        positions, indices, displayed = preview_arrays(data, budget)
        views = {}
        for name, (basis, scale, offset) in cameras.items():
            projected = positions @ basis * scale + offset
            mask = rasterize(projected[indices[i : i + 8192]] for i in range(0, displayed, 8192))
            views[name] = {"px_per_stl_unit": scale, **metrics(refs[name], mask)}
        results.append({"budget": budget, "displayed": displayed, "views": views})

    native = Path(_native.__file__)
    with native.open("rb") as library:
        native_digest = hashlib.file_digest(library, "sha256").hexdigest()
    print(
        json.dumps(
            {
                "source_triangles": count,
                "source_sha256": digest,
                "native_module": native.name,
                "native_sha256": native_digest,
                "frame_wh": [WIDTH, HEIGHT],
                "samples_per_axis": SAMPLES,
                "results": results,
                "wall_seconds": round(time.monotonic() - started, 2),
                "peak_rss_kib_linux": resource.getrusage(resource.RUSAGE_SELF).ru_maxrss,
            },
            indent=2,
        )
    )


if __name__ == "__main__":
    main()
