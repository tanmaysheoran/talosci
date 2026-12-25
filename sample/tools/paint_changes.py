import json
import sys
from pathlib import Path

import numpy as np
import trimesh
from scipy.spatial import cKDTree

RAMP = np.array([[0x2F, 0x6F, 0xED], [0x22, 0xB8, 0xCF], [0x8B, 0xC3, 0x4A], [0xFF, 0xC1, 0x07], [0xE5, 0x39, 0x35]]) / 255
STILL = np.array([0.66, 0.69, 0.73])
MOVED_MM = 0.02
MATCH_MM = 0.001
CREASE = np.radians(32)


def linear(colour):
    return np.where(colour <= 0.04045, colour / 12.92, ((colour + 0.055) / 1.055) ** 2.4)


def measured_by_talos(mesh, diff):
    points = np.array([sample[0] for sample in diff["heatmap_samples"]])
    moved = np.array([sample[1] for sample in diff["heatmap_samples"]])
    gap, owner = cKDTree(mesh.triangles_center).query(points)
    assert gap.max() < MATCH_MM
    return points, moved, owner


def every_triangle(mesh, diff):
    points, moved, owner = measured_by_talos(mesh, diff)
    assert len(points) == diff["added_triangles"]
    distance = np.zeros(len(mesh.faces))
    distance[owner] = moved
    return distance


def every_point(mesh, before, diff, parts):
    points, moved, _ = measured_by_talos(mesh, diff)
    checked = trimesh.proximity.closest_point(trimesh.load(before), points)[1]
    print(f"largest disagreement with {len(points)} Talos measurements: {np.abs(checked - moved).max():.4f} mm")
    assert np.abs(checked - moved).max() < 0.005
    distance = np.zeros(len(mesh.vertices))
    for part in sorted(Path(parts).parent.glob(f"{Path(parts).name}-*.npz")):
        saved = np.load(part)
        distance[saved["points"]] = saved["distance"]
    return distance


def main(diff_path, name, before, after, target, mm_per_unit, parts=None):
    files = json.load(open(diff_path))["files"]
    diff = next(entry["mesh_diff"] for entry in files if entry["path"] == name)
    mesh = trimesh.load(after)
    smooth = trimesh.graph.smooth_shade(mesh, angle=CREASE)
    if parts:
        amount = every_point(mesh, before, diff, parts)[cKDTree(mesh.vertices).query(smooth.vertices)[1]]
    else:
        distance = every_triangle(mesh, diff)
        corner = smooth.faces.ravel()
        area = np.repeat(trimesh.triangles.area(smooth.triangles), 3)
        order = cKDTree(mesh.triangles_center).query(smooth.triangles_center)[1]
        value = np.repeat(distance[order], 3)
        total = np.bincount(corner, weights=area, minlength=len(smooth.vertices))
        amount = np.bincount(corner, weights=area * value, minlength=len(smooth.vertices)) / np.maximum(total, 1e-12)
    level = np.clip(amount / diff["max_dev_mm"], 0, 1) * (len(RAMP) - 1)
    low = np.minimum(level.astype(int), len(RAMP) - 2)
    part = (level - low)[:, None]
    colour = RAMP[low] * (1 - part) + RAMP[low + 1] * part
    start = np.clip(amount / (4 * MOVED_MM), 0, 1)[:, None]
    colour = STILL * (1 - start) + colour * start
    rgba = np.ones((len(colour), 4))
    rgba[:, :3] = linear(colour)
    turn = np.array([[1, 0, 0], [0, 0, 1], [0, -1, 0]])
    painted = trimesh.Trimesh(
        smooth.vertices @ turn.T / mm_per_unit, smooth.faces, vertex_normals=smooth.vertex_normals @ turn.T, process=False,
    )
    painted.visual = trimesh.visual.ColorVisuals(painted, vertex_colors=(rgba * 255).round().astype(np.uint8))
    painted.export(target, include_normals=True)
    print(f"{target}: talos max {diff['max_dev_mm']:.3f} mm, painted max {amount.max():.3f} mm, {len(smooth.faces)} triangles")


if __name__ == "__main__":
    main(*sys.argv[1:6], float(sys.argv[6]), *sys.argv[7:])
