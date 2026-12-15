"""Unit tests for STL format sniffing, ASCII->binary conversion, and unit scaling."""

from __future__ import annotations

import struct
from pathlib import Path

import numpy as np
from talos_ci import TalosRepository
from talos_ci.stl_tools import (
    ascii_to_binary,
    read_binary_stl_arrays,
    scale_binary_stl,
    sniff_stl,
    stl_bbox,
    write_binary_stl,
)


def _cube_triangles(scale: float = 1.0) -> list[tuple[np.ndarray, np.ndarray, np.ndarray]]:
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
        (0, 2, 1), (0, 3, 2),
        (4, 5, 6), (4, 6, 7),
        (0, 1, 5), (0, 5, 4),
        (2, 3, 7), (2, 7, 6),
        (0, 4, 7), (0, 7, 3),
        (1, 2, 6), (1, 6, 5),
    ]
    return [(v[a], v[b], v[c]) for a, b, c in faces]


def _write_ascii_cube(dest: Path, scale: float = 1.0) -> None:
    lines = ["solid unit_cube"]
    for a, b, c in _cube_triangles(scale):
        n = np.cross(b - a, c - a)
        norm = float(np.linalg.norm(n)) or 1.0
        n = n / norm
        lines.append(f"  facet normal {n[0]:.6f} {n[1]:.6f} {n[2]:.6f}")
        lines.append("    outer loop")
        for pt in (a, b, c):
            lines.append(f"      vertex {pt[0]:.6f} {pt[1]:.6f} {pt[2]:.6f}")
        lines.append("    endloop")
        lines.append("  endfacet")
    lines.append("endsolid unit_cube\n")
    dest.write_text("\n".join(lines), encoding="utf-8")


def test_binary_stl_starting_with_solid_stays_binary(tmp_path: Path) -> None:
    stl_path = tmp_path / "solid_header.stl"
    write_binary_stl(stl_path, _cube_triangles(100.0), header_text="solid exported_binary_mesh")
    raw = stl_path.read_bytes()
    assert raw.startswith(b"solid ")
    assert len(raw) == 84 + 50 * 12

    fmt, count = sniff_stl(stl_path)
    assert fmt == "binary"
    assert count == 12


def test_ascii_to_binary_and_mesh_metadata_match(tmp_path: Path) -> None:
    ascii_path = tmp_path / "cube_ascii.stl"
    bin_path = tmp_path / "cube_bin.stl"
    _write_ascii_cube(ascii_path, scale=100.0)

    fmt, count = sniff_stl(ascii_path)
    assert fmt == "ascii"
    assert count is None

    info = ascii_to_binary(ascii_path, bin_path, scale=1.0)
    assert info["converted_from_ascii"] is True
    assert info["triangle_count"] == 12
    assert sniff_stl(bin_path) == ("binary", 12)

    repo = TalosRepository.init(tmp_path / "repo")
    (repo.root / "cube.stl").write_bytes(bin_path.read_bytes())
    ingested = repo.ingest_file("cube.stl")
    art = repo.get_artifact(ingested["artifact_id"])
    sem = art["semantic_meta"]
    assert sem["triangle_count"] == 12
    assert sem["watertight"] is True
    assert np.allclose(sem["bbox_min_mm"], [0.0, 0.0, 0.0], atol=1e-3)
    assert np.allclose(sem["bbox_max_mm"], [100.0, 100.0, 100.0], atol=1e-3)


def test_scale_binary_stl_meters_to_mm(tmp_path: Path) -> None:
    src = tmp_path / "hull_m.stl"
    dst = tmp_path / "hull_mm.stl"
    write_binary_stl(src, _cube_triangles(0.5), header_text="hull_meters")
    info = scale_binary_stl(src, dst, scale=1000.0)
    assert info["triangle_count"] == 12
    assert info["scale"] == 1000.0

    bmin, bmax = stl_bbox(dst)
    assert np.allclose(bmin, [0.0, 0.0, 0.0], atol=1e-3)
    assert np.allclose(bmax, [500.0, 500.0, 500.0], atol=1e-3)

    v0, _, _, _ = read_binary_stl_arrays(dst)
    assert v0.shape == (12, 3)


def test_invalid_stl_sniff(tmp_path: Path) -> None:
    bad = tmp_path / "garbage.stl"
    bad.write_bytes(b"not an stl" + struct.pack("<I", 999999))
    assert sniff_stl(bad) == ("invalid", None)
