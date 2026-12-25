"""Tests for JSON and binary mesh previews, their limits and revision pinning."""

from __future__ import annotations

import json
import struct
from pathlib import Path
from threading import BoundedSemaphore
from types import SimpleNamespace

import numpy as np
import pytest
from fastapi.testclient import TestClient
from preview_payload import read_preview, rgb_set
from talos_ci import _native
from talos_ci.cad_preview import stl_preview, write_colored_stl
from talos_ci.server import ServerSettings, create_app, mesh_previews
from talos_ci.stl_tools import write_binary_stl_arrays
from talos_ci.vcs import generate_wing_stl

WRITE = {"X-Talos-Request": "1"}
PREVIEW = "/api/repos/parts/mesh/preview"
WING = bytes(generate_wing_stl(span_segs=40, chord_segs=20))
WING_TRIANGLES = struct.unpack_from("<I", WING, 80)[0]
ASCII = (
    b"solid a\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 1 0\n"
    b"endloop\nendfacet\nendsolid a\n"
)


@pytest.fixture
def client(tmp_path: Path):
    app = create_app(ServerSettings(data_dir=tmp_path / "data"))
    with TestClient(app, base_url="https://talos.test") as session:
        assert (
            session.post("/api/projects", json={"name": "parts"}, headers=WRITE).status_code == 201
        )
        uploaded = session.post(
            "/api/repos/parts/uploads",
            data={
                "branch": "main",
                "message": "Add models",
                "stl_ascii": "keep",
                "stl_units": "mm",
                "paths[]": ["wing.stl", "ascii.stl"],
            },
            files=[
                ("files[]", ("wing.stl", WING, "model/stl")),
                ("files[]", ("ascii.stl", ASCII, "model/stl")),
            ],
            headers=WRITE,
        )
        assert uploaded.status_code == 201, uploaded.text
        yield session


def _get(client: TestClient, **params):
    return client.get(PREVIEW, params={"rev": "main", "path": "wing.stl", **params})


def test_binary_and_json_describe_the_same_mesh(client: TestClient) -> None:
    exact = _get(client)
    packed = _get(client, format="binary", original=True)
    assert exact.status_code == packed.status_code == 200, packed.text
    assert exact.headers["content-type"] == "application/json"
    assert packed.headers["content-type"] == "application/octet-stream"
    assert exact.headers["x-talos-snapshot"] == packed.headers["x-talos-snapshot"]
    assert len(bytes.fromhex(packed.headers["x-talos-snapshot"])) == 32

    expected, preview = exact.json(), read_preview(packed.content)
    assert preview["original_triangle_count"] == WING_TRIANGLES
    assert preview["preview_triangle_count"] == WING_TRIANGLES
    assert preview["decimated"] is False
    assert preview["has_vertex_colors"] is ("vertex_colors" in expected)
    for field in ("vertex_count", "bbox_min", "bbox_max"):
        assert preview[field] == expected[field]
    for field in ("positions", "normals", "indices"):
        np.testing.assert_array_equal(
            preview[field], np.asarray(expected[field], dtype=preview[field].dtype)
        )


def test_reduced_previews_stay_within_the_budget(client: TestClient) -> None:
    preview = read_preview(_get(client, format="binary", max_triangles=500).content)
    assert preview["decimated"] is True
    assert preview["original_triangle_count"] == WING_TRIANGLES
    assert 0 < preview["preview_triangle_count"] <= 500
    assert preview["indices"].max() < preview["vertex_count"]


@pytest.mark.parametrize(
    ("params", "status"),
    [
        ({"max_triangles": 200_000}, 200),
        ({"max_triangles": 200_001}, 422),
        ({"max_triangles": 99}, 422),
        ({"max_triangles": 2_000_000, "format": "binary"}, 200),
        ({"max_triangles": 2_000_001, "format": "binary"}, 422),
        ({"format": "gltf"}, 422),
        ({"max_triangles": 100, "original": True}, 413),
        ({"max_triangles": 100, "original": True, "format": "binary"}, 413),
        ({"path": "missing.stl", "format": "binary"}, 404),
        ({"path": "ascii.stl", "format": "binary"}, 404),
        ({"rev": "missing", "format": "binary"}, 404),
    ],
)
def test_preview_limits_and_errors(client: TestClient, params: dict, status: int) -> None:
    response = _get(client, **params)
    assert response.status_code == status, response.text[:200]
    if status == 413:
        assert str(WING_TRIANGLES) in response.json()["detail"]


def test_large_previews_wait_for_a_slot(client: TestClient, monkeypatch) -> None:
    busy = BoundedSemaphore(1)
    busy.acquire()
    monkeypatch.setattr(mesh_previews, "_large_previews", busy)
    monkeypatch.setattr(mesh_previews, "LARGE_PREVIEW_WAIT_SECONDS", 0.01)
    refused = _get(client, format="binary", max_triangles=1_000_000)
    assert refused.status_code == 503
    assert refused.headers["retry-after"] == "5"
    assert _get(client, format="binary").status_code == 200
    busy.release()
    assert _get(client, format="binary", max_triangles=1_000_000).status_code == 200
    assert busy.acquire(blocking=False)


def test_preview_reads_the_snapshot_resolved_at_the_start() -> None:
    requested = []

    def preview_at_rev(rev, path, budget, original):
        requested.append((rev, path, budget, original))
        return SimpleNamespace(to_bytes=lambda: b"payload")

    repository = SimpleNamespace(
        get_snapshot=lambda rev: {"id": f"resolved-{rev}"},
        _native=SimpleNamespace(preview_at_rev=preview_at_rev),
    )
    options = mesh_previews.PreviewOptions("binary", 1_000, True)
    response = mesh_previews.snapshot_preview(
        repository, "main", "wing.stl", options, quality="standard", part=None
    )
    assert response.body == b"payload"
    assert response.headers["x-talos-snapshot"] == "resolved-main"
    assert requested == [("resolved-main", "wing.stl", 1_000, True)]


def test_native_preview_rejects_unsafe_input() -> None:
    with pytest.raises(ValueError):
        _native.preview_stl(WING, 0)
    with pytest.raises(ValueError):
        _native.preview_stl(WING, 2_000_001)
    with pytest.raises(_native.PreviewLimitError):
        _native.preview_stl(WING, WING_TRIANGLES - 1, True)
    for damaged in (b"", WING[:83], WING[:-1]):
        with pytest.raises(RuntimeError):
            _native.preview_stl(damaged, 1_000)


def test_irreducible_meshes_are_never_silently_oversized(tmp_path: Path) -> None:
    corners = np.array([[0, 0, 0], [1, 0, 0], [0, 1, 0], [0, 0, 1]], dtype=np.float32)
    faces = np.array([[0, 2, 1], [0, 1, 3], [1, 2, 3], [0, 3, 2]])
    shells = corners + np.arange(100, dtype=np.float32)[:, None, None] * [5, 0, 0]
    triangles = shells[:, faces].reshape(-1, 3, 3)
    path = tmp_path / "shells.stl"
    write_binary_stl_arrays(path, triangles[:, 0], triangles[:, 1], triangles[:, 2])
    preview = _native.preview_stl(path.read_bytes(), 100)
    with pytest.raises(_native.PreviewLimitError, match="400"):
        preview.to_bytes()
    assert json.loads(preview.to_json())["preview_triangle_count"] == 400


def test_face_colors_reach_both_formats(tmp_path: Path) -> None:
    corners = np.arange(36, dtype=np.float32).reshape(12, 3)
    v0, v1, v2 = corners, corners + [5, 0, 0], corners + [0, 5, 0]
    colors = np.full((12, 3), -1, dtype=np.int16)
    path = tmp_path / "colored.stl"
    assert write_colored_stl(path, v0, v1, v2, colors) is False
    assert not path.exists()

    colors[:] = (201, 33, 7)
    colors[8:] = (0, 0, 255)
    assert write_colored_stl(path, v0, v1, v2, colors) is True
    preview = stl_preview(path, max_triangles=1_000)
    packed = read_preview(preview.to_bytes())
    assert packed["has_vertex_colors"] is True
    assert rgb_set(packed["vertex_colors"]) == {(201, 33, 7), (0, 0, 255)}

    colors[:4] = -1
    assert write_colored_stl(path, v0, v1, v2, colors) is True
    partial = read_preview(stl_preview(path, max_triangles=1_000).to_bytes())
    assert len(rgb_set(partial["vertex_colors"])) == 3
    assert (204, 204, 204) in rgb_set(partial["vertex_colors"])
    with pytest.raises(RuntimeError, match="one RGB triple"):
        _native.preview_stl(path.read_bytes(), 1_000, face_rgb=b"abc")
