"""CLI tests for the reciprocal OpenFOAM point map."""

import hashlib
import struct
import subprocess
import sys
from pathlib import Path

import pytest

SCRIPT = Path(__file__).resolve().parents[1] / "scripts" / "pair-polymesh-points.py"
UNPAIRED = 0xFFFFFFFF


def write_points(path, xs):
    header = b'FoamFile\n{format binary; arch "LSB;label=32;scalar=64";}\n'
    coordinates = b"".join(struct.pack("<3d", x, 0, 0) for x in xs)
    path.write_bytes(header + str(len(xs)).encode() + b"\n(" + coordinates + b")\n")


def run_pair(tmp_path, base, target, block_points=2):
    base_path, target_path, output = (tmp_path / name for name in ("base", "target", "map.u32"))
    write_points(base_path, base)
    write_points(target_path, target)
    result = subprocess.run(
        [
            sys.executable,
            str(SCRIPT),
            str(base_path),
            str(target_path),
            str(output),
            "--block-points",
            str(block_points),
            "--workers",
            "2",
        ],
        check=False,
        capture_output=True,
        text=True,
    )
    return result, output


def assert_map(result, output, expected):
    assert result.returncode == 0, result.stderr
    raw = output.read_bytes()
    assert raw == struct.pack(f"<{len(expected)}I", *expected)
    assigned = [value for value in expected if value != UNPAIRED]
    assert len(assigned) == len(set(assigned))
    assert hashlib.sha256(raw).hexdigest() in result.stdout


@pytest.mark.parametrize("block_points", [1, 2, 4])
def test_permutation_additions_and_removals(tmp_path, block_points):
    result, output = run_pair(tmp_path, [0, 10, 20, 30, 40], [40, 21, 0, 20, 100, 30], block_points)

    assert_map(result, output, [4, UNPAIRED, 0, 2, UNPAIRED, 3])
    assert "Base matched: 4/5" in result.stdout
    assert "Target matched: 4/6" in result.stdout


def test_rejects_duplicates_and_equidistant_points_in_both_directions(tmp_path):
    result, output = run_pair(
        tmp_path,
        [0.0, -0.0, 10, 20, 30, 40, 60, 80],
        [0, 10, 10, 25, 40, 60, 70],
    )

    assert_map(result, output, [UNPAIRED, UNPAIRED, UNPAIRED, UNPAIRED, 5, 6, UNPAIRED])
    assert "target → base: 4 unique nearest, 3 ambiguous ties" in result.stdout
    assert "base → target: 7 unique nearest, 1 ambiguous ties" in result.stdout


@pytest.mark.parametrize(
    ("base", "target", "expected"),
    [
        ([10], [9, 11], [UNPAIRED, UNPAIRED]),
        ([10], [9, 10], [UNPAIRED, 0]),
        ([10], [9], [0]),  # No distance cutoff.
        ([], [9], [UNPAIRED]),
        ([10], [], []),
        ([1e200], [-1e200], [UNPAIRED]),  # No finite distance returned by the tree.
    ],
)
def test_singleton_and_missing_neighbors(tmp_path, base, target, expected):
    result, output = run_pair(tmp_path, base, target, block_points=1)
    assert_map(result, output, expected)


@pytest.mark.parametrize(("base", "target"), [([float("nan")], [0]), ([0], [float("inf")])])
def test_nonfinite_coordinates_are_rejected_before_output(tmp_path, base, target):
    result, output = run_pair(tmp_path, base, target)
    assert result.returncode != 0
    assert "has nonfinite coordinates" in result.stderr
    assert not output.exists()


def test_existing_map_is_preserved(tmp_path):
    output = tmp_path / "map.u32"
    output.write_bytes(b"existing data")
    result, _ = run_pair(tmp_path, [0], [0])
    assert result.returncode != 0
    assert "output already exists" in result.stderr
    assert output.read_bytes() == b"existing data"
