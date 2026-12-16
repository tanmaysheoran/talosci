"""Tests for point-file mapping and bidirectional geometry comparison."""

import gzip
import runpy
import subprocess
import sys
from pathlib import Path

import numpy as np
import pytest

SCRIPT = Path(__file__).resolve().parents[1] / "scripts" / "compare-polymesh-points.py"


@pytest.fixture
def tools(monkeypatch):
    monkeypatch.syspath_prepend(str(SCRIPT.parent))
    return runpy.run_path(str(SCRIPT))


def points(*x):
    return np.array([(value, 0, 0) for value in x], dtype="<f8").reshape(-1, 3)


def write_points(path, coordinates, arch="LSB;label=32;scalar=64", missing_bytes=0):
    header = (
        f'FoamFile\n{{\nformat binary;\narch "{arch}";\n}}\n/* separator */\n{len(coordinates)}\n('
    ).encode()
    payload = coordinates.tobytes()
    path.write_bytes(header + payload[: len(payload) - missing_bytes] + b")\n")
    return len(header)


def test_open_points_maps_from_first_payload_byte(tmp_path, tools):
    path = tmp_path / "points"
    # The least significant byte of this value is ASCII whitespace.
    coordinates = points(1.0 + 10 * np.spacing(1.0), -1)
    offset = write_points(path, coordinates)
    mapped = tools["open_points"](path)
    assert isinstance(mapped, np.memmap)
    assert mapped.dtype.str == "<f8"
    assert mapped.offset == offset
    np.testing.assert_array_equal(mapped, coordinates)


def test_open_points_maps_an_empty_list(tmp_path, tools):
    path = tmp_path / "points"
    offset = write_points(path, points())
    mapped = tools["open_points"](path)
    assert mapped.shape == (0, 3)
    assert mapped.offset == offset


@pytest.mark.parametrize(
    ("arch", "missing_bytes", "message"),
    [
        ("MSB;label=32;scalar=64", 0, "big-endian"),
        ("LSB;label=32;scalar=32", 0, "32-bit scalars"),
        ("LSB;label=32;scalar=64", 1, "truncated"),
    ],
)
def test_open_points_rejects_unsupported_or_truncated(
    tmp_path, tools, arch, missing_bytes, message
):
    path = tmp_path / "points"
    write_points(path, points(1, 2), arch=arch, missing_bytes=missing_bytes)
    with pytest.raises(ValueError, match=message):
        tools["open_points"](path)


def test_permuted_vertices_include_exact_matches(tools):
    data = points(0, 1, 4, 10)
    permutation = [2, 3, 0, 1]
    distances, spacing = tools["geometry_distances"](data[permutation], data, block_size=2)
    np.testing.assert_array_equal(distances, [0, 0, 0, 0])
    np.testing.assert_array_equal(spacing, [3, 6, 1, 1])


def test_additions_and_removals_are_asymmetric_and_keep_matching_references(tools):
    old, new = points(0, 1, 6), points(0, 3, 6, 7)
    geom = tools["geometry_distances"]
    np.testing.assert_array_equal(geom(old, new, block_size=2), [[0, 1, 0], [3, 3, 1]])
    np.testing.assert_array_equal(geom(new, old, block_size=2), [[0, 2, 0, 1], [1, 1, 5, 5]])


def test_distances_scale_but_ratios_are_invariant(tools):
    queries, ref = points(2, 3, 6), points(0, 1, 4, 7)
    geom = tools["geometry_distances"]
    distances, spacing = geom(queries, ref)
    scaled_distances, scaled_spacing = geom(queries * 25, ref * 25)
    np.testing.assert_allclose(scaled_distances, distances * 25)
    np.testing.assert_allclose(scaled_spacing, spacing * 25)
    np.testing.assert_allclose(scaled_distances / scaled_spacing, distances / spacing)


def test_spacing_skips_duplicate_coordinates_in_and_across_blocks(tools):
    queries, ref = points(0, 1, 6), points(0, 0, 8, 0, 0, 3)
    distances, spacing = tools["geometry_distances"](queries, ref, block_size=3)
    np.testing.assert_array_equal(distances, [0, 1, 2])
    np.testing.assert_array_equal(spacing, [3, 3, 5])


@pytest.mark.parametrize("copies", [7, 135])
def test_full_tree_spacing_resolves_deep_duplicated_neighbors(tools, monkeypatch, copies):
    queries = points(0, 1, 6)
    reference = points(*([0] * copies), 3, 8)
    geom = tools["geometry_distances"]
    expected = geom(queries, reference, block_size=10)
    original_tree = tools["cKDTree"]
    tree_sizes = []

    def record_tree(block, *args, **kwargs):
        tree_sizes.append(len(block))
        return original_tree(block, *args, **kwargs)

    monkeypatch.setitem(geom.__globals__, "cKDTree", record_tree)
    monkeypatch.setitem(geom.__globals__, "TREE_BLOCK", 10)
    np.testing.assert_array_equal(
        geom(queries, reference, block_size=10, full_tree=True),
        expected,
    )
    assert tree_sizes[0] == len(reference)
    if copies < 128:
        assert len(tree_sizes) == 1
    else:
        assert tree_sizes[1:] and max(tree_sizes[1:]) <= 10


def test_blocked_geometry_matches_brute_force_in_three_dimensions(tools):
    rng = np.random.default_rng(10)
    reference = rng.normal(size=(41, 3))
    queries = np.vstack([reference[::4], rng.normal(size=(15, 3))])
    pairwise = np.linalg.norm(queries[:, None] - reference[None, :], axis=2)
    nearest = reference[pairwise.argmin(axis=1)]
    neighbors = np.linalg.norm(nearest[:, None] - reference[None, :], axis=2)
    neighbors[neighbors == 0] = np.inf
    distances, spacing = tools["geometry_distances"](queries, reference, block_size=7)
    np.testing.assert_allclose(distances, pairwise.min(axis=1))
    np.testing.assert_allclose(spacing, neighbors.min(axis=1))


@pytest.mark.parametrize("reference", [points(), points(2), points(2, 2, 2)])
def test_unavailable_spacing(tools, reference):
    distances, spacing = tools["geometry_distances"](points(2, 3), reference, block_size=2)
    np.testing.assert_array_equal(distances, [0, 1] if len(reference) else [np.inf, np.inf])
    np.testing.assert_array_equal(spacing, [np.inf, np.inf])


def test_sampling_is_seeded_without_replacement(tools):
    population = points(*range(300))
    sample = tools["sample_points"]
    first = sample(population, 50, np.random.default_rng(4))
    np.testing.assert_array_equal(first, sample(population, 50, np.random.default_rng(4)))
    assert not np.array_equal(first, sample(population, 50, np.random.default_rng(5)))
    assert len(np.unique(first[:, 0])) == 50
    assert np.isin(first[:, 0], population[:, 0]).all()
    assert sample(population, 500, np.random.default_rng(4)) is population


@pytest.mark.parametrize("tree_flags", [[], ["--full-tree"]])
def test_cli_geometry_includes_focus_and_both_directions(tmp_path, tree_flags):
    old, new = tmp_path / "old", tmp_path / "new"
    write_points(old, points(0, 0.02, 0.08))
    write_points(new, points(0, 0.02, 0.09, 0.10))
    focus = tmp_path / "focus.stl.gz"
    focus.write_bytes(gzip.compress(b"solid focus\nvertex 0 0 0\nendsolid\n"))
    result = subprocess.run(
        [
            sys.executable,
            str(SCRIPT),
            str(old),
            str(new),
            "--geometry",
            "--focus",
            str(focus),
            *tree_flags,
        ],
        check=True,
        capture_output=True,
        text=True,
    ).stdout
    assert "old -> new: 3 of 3 queries; 4 reference vertices" in result
    assert "new -> old: 4 of 4 queries; 3 reference vertices" in result
    close = [line.split() for line in result.splitlines() if line.lstrip().startswith("0 to 0.05")]
    assert len(close) == 2
    assert all(
        row[3:] == ["2", "2", "2", "0", "0", "0", "0", "100.00%", "100.00%", "100.00%"]
        for row in close
    )
    assert "bit-identical" not in result


def test_cli_defaults_to_hash_comparison(tmp_path):
    old, new = tmp_path / "old", tmp_path / "new"
    write_points(old, points(0, 1, 2))
    write_points(new, points(1, 2, 3))
    result = subprocess.run(
        [sys.executable, str(SCRIPT), str(old), str(new)],
        check=True,
        capture_output=True,
        text=True,
    ).stdout
    assert "bit-identical to some old point: 2 (66.6667%)" in result
    assert "unmatched: 1 new points, 1 old points" in result


@pytest.mark.parametrize("empty_old", [True, False])
def test_cli_hash_rejects_empty_inputs(tmp_path, empty_old):
    old, new = tmp_path / "old", tmp_path / "new"
    write_points(old, points() if empty_old else points(0))
    write_points(new, points(0) if empty_old else points())
    result = subprocess.run(
        [sys.executable, str(SCRIPT), str(old), str(new)],
        check=False,
        capture_output=True,
        text=True,
    )
    assert result.returncode == 2
    assert "hash comparison requires two nonempty point files" in result.stderr


def test_cli_full_tree_requires_geometry(tmp_path):
    result = subprocess.run(
        [sys.executable, str(SCRIPT), str(tmp_path / "old"), str(tmp_path / "new"), "--full-tree"],
        check=False,
        capture_output=True,
        text=True,
    )
    assert result.returncode == 2
    assert "--full-tree require --geometry" in result.stderr
