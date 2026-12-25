import json
from collections import Counter
from math import isfinite
from pathlib import Path

import pytest

DEMO_DATA = Path(__file__).resolve().parents[1] / "web/public/demo-data.json"
WING_PATH = "build/rear_wing.stl"


@pytest.fixture(scope="module")
def demo_bundle():
    return json.loads(DEMO_DATA.read_text(encoding="utf-8"))


@pytest.mark.parametrize("side", ["base", "head"])
def test_static_demo_wing_has_exact_closed_geometry(demo_bundle, side):
    diff = demo_bundle["diff"]
    assert WING_PATH in diff["mesh_paths"]
    metrics = diff["geometry_check"][side]["metrics"]
    preview = demo_bundle["meshes"][WING_PATH][side]

    triangle_count = metrics["triangle_count"]
    assert triangle_count > 0
    assert preview["decimated"] is False
    assert preview["original_triangle_count"] == triangle_count
    assert preview["preview_triangle_count"] == triangle_count

    positions = preview["positions"]
    assert len(positions) == 3 * preview["vertex_count"]
    assert all(isfinite(coordinate) for coordinate in positions)
    vertices = list(zip(positions[::3], positions[1::3], positions[2::3], strict=True))

    indices = preview["indices"]
    assert len(indices) == 3 * triangle_count
    assert all(type(index) is int and 0 <= index < len(vertices) for index in indices)
    assert len({vertices[index] for index in indices}) == metrics["vertex_count"]

    directed_edges = Counter()
    for i, j, k in zip(indices[::3], indices[1::3], indices[2::3], strict=True):
        a, b, c = vertices[i], vertices[j], vertices[k]
        assert len({a, b, c}) == 3
        directed_edges.update(((a, b), (b, c), (c, a)))

    for (start, end), count in directed_edges.items():
        reverse_count = directed_edges[end, start]
        assert (count, reverse_count) == (1, 1), f"{start} → {end}"
