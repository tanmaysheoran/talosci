"""Integration tests for M3: model analysis (binary, ASCII, meters, unknown rule set) and normalization."""

from __future__ import annotations

from pathlib import Path

import numpy as np
from fastapi.testclient import TestClient
from talos_ci.server import ServerSettings, create_app
from talos_ci.stl_tools import write_binary_stl


def _cube_triangles(scale: float = 1.0):
    v = [
        np.array([0, 0, 0], dtype=np.float32) * scale,
        np.array([1, 0, 0], dtype=np.float32) * scale,
        np.array([1, 1, 0], dtype=np.float32) * scale,
        np.array([0, 1, 0], dtype=np.float32) * scale,
        np.array([0, 0, 1], dtype=np.float32) * scale,
        np.array([1, 0, 1], dtype=np.float32) * scale,
        np.array([1, 1, 1], dtype=np.float32) * scale,
        np.array([0, 1, 1], dtype=np.float32) * scale,
    ]
    faces = [
        (0, 2, 1), (0, 3, 2), (4, 5, 6), (4, 6, 7),
        (0, 1, 5), (0, 5, 4), (2, 3, 7), (2, 7, 6),
        (0, 4, 7), (0, 7, 3), (1, 2, 6), (1, 6, 5),
    ]
    return [(v[a], v[b], v[c]) for a, b, c in faces]


def _write_ascii_cube(dest: Path, scale: float = 1.0) -> None:
    lines = ["solid cube"]
    for a, b, c in _cube_triangles(scale):
        lines.append("  facet normal 0 0 1")
        lines.append("    outer loop")
        for pt in (a, b, c):
            lines.append(f"      vertex {pt[0]:.6f} {pt[1]:.6f} {pt[2]:.6f}")
        lines.append("    endloop")
        lines.append("  endfacet")
    lines.append("endsolid cube\n")
    dest.write_text("\n".join(lines), encoding="utf-8")

WRITE = {"X-Talos-Request": "1"}


def _client(tmp_path: Path) -> TestClient:
    app = create_app(ServerSettings(data_dir=tmp_path / "data"))
    return TestClient(app, base_url="https://talos.test")


def test_model_analysis_binary_ascii_meters_and_unknown_ruleset(tmp_path: Path) -> None:
    client = _client(tmp_path)
    assert client.post(
        "/api/projects",
        json={"name": "wing-lab", "regulation_profile": "fsae-2026"},
        headers=WRITE,
    ).status_code == 201

    # 1. Binary STL in mm inside FSAE box (translated into z=[200..300])
    bin_mm = tmp_path / "good_mm.stl"
    tris_mm = [(a + [0, 0, 200], b + [0, 0, 200], c + [0, 0, 200]) for a, b, c in _cube_triangles(100.0)]
    write_binary_stl(bin_mm, tris_mm)

    # 2. Binary STL in meters (0.5m cube -> largest extent 0.5 <= 10 -> unit_hint="meters")
    bin_m = tmp_path / "hull_m.stl"
    write_binary_stl(bin_m, _cube_triangles(0.5))

    # 3. ASCII STL kept as ASCII
    ascii_stl = tmp_path / "raw_ascii.stl"
    _write_ascii_cube(ascii_stl, scale=100.0)

    up = client.post(
        "/api/repos/wing-lab/uploads",
        data={
            "branch": "main",
            "message": "Upload test models",
            "stl_ascii": "keep",
            "stl_units": "mm",
            "paths[]": ["cad/good_mm.stl", "cad/hull_m.stl", "cad/raw_ascii.stl"],
        },
        files=[
            ("files[]", ("good_mm.stl", bin_mm.read_bytes(), "model/stl")),
            ("files[]", ("hull_m.stl", bin_m.read_bytes(), "model/stl")),
            ("files[]", ("raw_ascii.stl", ascii_stl.read_bytes(), "model/stl")),
        ],
        headers=WRITE,
    )
    assert up.status_code == 201, up.text
    snap1 = up.json()["snapshot_id"]

    # Analyze binary mm model
    a_good = client.get("/api/repos/wing-lab/models/analysis", params={"rev": snap1, "path": "cad/good_mm.stl"})
    assert a_good.status_code == 200, a_good.text
    d_good = a_good.json()
    assert d_good["missing_reason"] is None
    assert d_good["mesh"]["triangle_count"] == 12
    assert d_good["mesh"]["watertight"] is True
    assert d_good["dimensions"] == {"chord_mm": 100.0, "span_mm": 100.0, "height_mm": 100.0}
    assert d_good["unit_hint"] is None
    assert d_good["legality"]["known"] is True
    assert d_good["legality"]["compliant"] is True
    assert d_good["cfd"]["ready"] is True

    # Analyze meters model -> unit_hint="meters"
    a_m = client.get("/api/repos/wing-lab/models/analysis", params={"rev": snap1, "path": "cad/hull_m.stl"})
    assert a_m.status_code == 200
    d_m = a_m.json()
    assert d_m["unit_hint"] == "meters"
    assert any("meters" in w for w in d_m["cfd"]["warnings"])

    # Analyze ASCII model -> missing_reason="ascii_stl"
    a_ascii = client.get("/api/repos/wing-lab/models/analysis", params={"rev": snap1, "path": "cad/raw_ascii.stl"})
    assert a_ascii.status_code == 200
    d_ascii = a_ascii.json()
    assert d_ascii["missing_reason"] == "ascii_stl"
    assert d_ascii["mesh"] is None

    # Normalize ASCII model to binary via POST /models/normalize
    norm = client.post(
        "/api/repos/wing-lab/models/normalize",
        json={"branch": "main", "parent": snap1, "path": "cad/raw_ascii.stl", "convert_ascii": True, "units": "mm"},
        headers=WRITE,
    )
    assert norm.status_code == 201, norm.text
    snap2 = norm.json()["snapshot_id"]
    a_converted = client.get("/api/repos/wing-lab/models/analysis", params={"rev": snap2, "path": "cad/raw_ascii.stl"})
    assert a_converted.status_code == 200
    assert a_converted.json()["missing_reason"] is None
    assert a_converted.json()["mesh"]["triangle_count"] == 12

    # Unknown regulation profile -> reported as known=False instead of silently using FSAE
    assert client.post(
        "/api/projects",
        json={"name": "custom-aero", "regulation_profile": "lmp2-experimental"},
        headers=WRITE,
    ).status_code == 201
    up2 = client.post(
        "/api/repos/custom-aero/uploads",
        data={"branch": "main", "message": "Upload", "paths[]": ["wing.stl"]},
        files=[("files[]", ("wing.stl", bin_mm.read_bytes(), "model/stl"))],
        headers=WRITE,
    )
    assert up2.status_code == 201
    a_unknown = client.get("/api/repos/custom-aero/models/analysis", params={"rev": "main", "path": "wing.stl"})
    assert a_unknown.status_code == 200
    assert a_unknown.json()["legality"]["known"] is False
    assert a_unknown.json()["legality"]["regulation_profile"] == "lmp2-experimental"
