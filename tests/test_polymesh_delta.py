"""CLI round-trip and integrity tests for the experimental OpenFOAM points codec."""

import hashlib
import io
import struct
import subprocess
import sys
from pathlib import Path

import pyarrow as pa
import pytest

SCRIPT = Path(__file__).resolve().parents[1] / "scripts" / "benchmark_polymesh_delta.py"


def points_file(rows, object_name: str, trailer: bytes) -> bytes:
    header = (
        "FoamFile\n{\n"
        '    version 2.0;\n    format binary;\n    arch "LSB;label=32;scalar=64";\n'
        f"    class vectorField;\n    object {object_name};\n}}\n"
        f"\n// Exact header bytes matter.\n{len(rows)}\n("
    ).encode()
    return header + b"".join(struct.pack("<3d", *row) for row in rows) + b")" + trailer


def cli(*args):
    return subprocess.run(
        [sys.executable, str(SCRIPT), *map(str, args)],
        capture_output=True,
        text=True,
        check=False,
    )


@pytest.fixture
def delta(tmp_path):
    base = tmp_path / "base"
    target = tmp_path / "target"
    patch = tmp_path / "patch"
    base.write_bytes(
        points_file([(0, 0, 0), (5, 4, 0), (3, 2, 1), (9, 8, 7)], "base", b"\n// base")
    )
    target.write_bytes(
        points_file(
            [(9, 8, 7), (-0.0, 0, -0.0), (9, 8, 7), (5.125, 4, -0.0), (5, 4, 0), (0, 0, 0)],
            "target",
            b"\r\n// target metadata\n\x00\xff\n",
        )
    )
    result = cli("encode", base, target, patch, "--block-points", 3)
    assert result.returncode == 0, result.stderr
    assert f"Encoded {patch.stat().st_size:,} bytes" in result.stdout
    return base, target, patch


def test_round_trip_uses_only_base_and_patch(delta, tmp_path):
    base, target, patch = delta
    output = tmp_path / "reconstructed"
    expected = target.read_bytes()
    target.unlink()

    result = cli("decode", base, patch, output)

    assert result.returncode == 0, result.stderr
    assert output.read_bytes() == expected
    assert hashlib.sha256(expected).hexdigest() in result.stdout


def test_mapping_selects_nearest_labels_in_target_order(delta):
    _, _, patch = delta
    stream = io.BytesIO(patch.read_bytes())
    header = struct.Struct("<8sQQQI32s")
    _, _, rows, prefix, block_points, _ = header.unpack(stream.read(header.size))
    stream.seek(struct.calcsize("<Q32s"), io.SEEK_CUR)

    def frame():
        (size,) = struct.unpack("<I", stream.read(4))
        return stream.read(size)

    block_bytes = 24 * block_points
    for _ in range(0, prefix, block_bytes):
        frame()
    codec = pa.Codec("zstd")
    labels = []
    for start in range(0, rows, block_points):
        count = min(block_points, rows - start)
        planes = codec.decompress(frame(), 4 * count).to_pybytes()
        frame()  # Coordinate residual, unnecessary for inspecting the labels.
        label = 0
        for row in range(count):
            delta_bytes = bytes(planes[byte * count + row] for byte in range(4))
            label = (label + int.from_bytes(delta_bytes, "little")) % 2**32
            labels.append(label)

    assert labels == [3, 0, 3, 1, 1, 0]


def test_rejects_wrong_base_even_when_point_coordinates_match(delta, tmp_path):
    base, _, patch = delta
    wrong_base = tmp_path / "wrong_base"
    wrong_base.write_bytes(base.read_bytes().replace(b"// base", b"// fake"))
    output = tmp_path / "reconstructed"

    result = cli("decode", wrong_base, patch, output)

    assert result.returncode != 0
    assert "base file identity" in result.stderr
    assert not output.exists()


@pytest.mark.parametrize("corruption", ["compressed frame", "checksum", "truncated", "trailing"])
def test_rejects_damaged_patch(delta, tmp_path, corruption):
    base, _, patch = delta
    data = bytearray(patch.read_bytes())
    if corruption == "compressed frame":
        frame_start = struct.calcsize("<8sQQQI32sQ32sI")
        data[frame_start] ^= 1
    elif corruption == "checksum":
        data[-1] ^= 1
    elif corruption == "truncated":
        del data[-50:]
    else:
        data.extend(b"\x00")
    patch.write_bytes(data)
    output = tmp_path / "reconstructed"

    result = cli("decode", base, patch, output)

    assert result.returncode != 0
    assert "Traceback" not in result.stderr
    assert not output.exists()


def test_rejects_target_digest_mismatch_even_with_valid_patch_checksum(delta, tmp_path):
    base, _, patch = delta
    data = bytearray(patch.read_bytes())
    data[struct.calcsize("<8sQQQI")] ^= 1
    data[-32:] = hashlib.sha256(data[:-32]).digest()
    patch.write_bytes(data)
    output = tmp_path / "reconstructed"

    result = cli("decode", base, patch, output)

    assert result.returncode != 0
    assert "decoded target identity" in result.stderr
    assert not output.exists()


@pytest.mark.parametrize(
    ("base_rows", "target_rows"), [([], [(1, 2, 3), (-0.0, 0, 1)]), ([(1, 2, 3)], [])]
)
def test_empty_point_array(tmp_path, base_rows, target_rows):
    base, target, patch, output = (tmp_path / name for name in ("base", "target", "patch", "out"))
    base.write_bytes(points_file(base_rows, "base", b"\n"))
    target.write_bytes(points_file(target_rows, "target", b"\n"))

    result = cli("encode", base, target, patch, "--block-points", 1)
    assert result.returncode == 0, result.stderr
    result = cli("decode", base, patch, output)
    assert result.returncode == 0, result.stderr
    assert output.read_bytes() == target.read_bytes()
