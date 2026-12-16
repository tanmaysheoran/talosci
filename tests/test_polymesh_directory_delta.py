"""Complete-directory codec round trips and wrapper integrity checks."""

import hashlib
import json
import os
import shutil
import struct
import subprocess
import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[1]
SCRIPT = ROOT / "scripts" / "polymesh_delta.py"
RUST = ROOT / "target/release/examples/polymesh_delta"


def header(name, kind, variant):
    mode = "ascii" if name == "boundary" else "binary"
    return (
        f"// {variant}\r\nFoamFile\n{{version 2.0; format {mode}; class {kind}; "
        f'arch "LSB;label=32;scalar=64"; object {name};}}\n'
    ).encode()


def foam_list(count, payload):
    return str(count).encode() + b"\n(" + payload + b")\r\n"


def words(values):
    return foam_list(len(values), struct.pack(f"<{len(values)}i", *values))


def write_mesh(directory, variant):
    """Two tetrahedra sharing a face, with optional renumbering and winding changes."""
    directory.mkdir()
    vertices = [(0, 0, 0), (1, 0, 0), (0, 1, 0), (0, 0, 1), (0, 0, -1)]
    faces = [(0, 1, 2), (0, 3, 1), (1, 3, 2), (2, 3, 0), (0, 1, 4), (1, 2, 4), (2, 0, 4)]
    owner = [0, 0, 0, 0, 1, 1, 1]
    neighbour = [1]
    if variant == "target":
        vertex_order = [4, 1, 3, 0, 2]
        vertices = [vertices[i] for i in vertex_order]
        vertices[3] = (-0.0, 0, 0)
        order = [0, 6, 5, 4, 3, 2, 1]
        faces = [tuple(vertex_order.index(v) for v in reversed(faces[i])) for i in order]
        owner = [1 - owner[i] for i in order]
        neighbour = [0] + [-1] * 6
    labels = [v for face in faces for v in face]
    coordinates = b"".join(struct.pack("<3d", *v) for v in vertices)
    payloads = {
        "points": ("vectorField", foam_list(len(vertices), coordinates)),
        "faces": ("faceCompactList", words(list(range(0, len(labels) + 1, 3))) + words(labels)),
        "owner": ("labelList", words(owner)),
        "neighbour": ("labelList", words(neighbour)),
        "boundary": (
            "polyBoundaryMesh",
            foam_list(1, b"\nwall{type wall; nFaces 6; startFace 1;}\n"),
        ),
    }
    for name, (kind, payload) in payloads.items():
        (directory / name).write_bytes(header(name, kind, variant) + payload + b"// trailer\r\n")
    (directory / "cellZones").write_bytes(b"\x00\xff\r\n" + variant.encode())
    (directory / ("dropped" if variant == "base" else "new \u00b5.dat")).write_bytes(b"\x80\0tail")


def cli(*args, binary, scratch, **env):
    return subprocess.run(
        [
            sys.executable,
            str(SCRIPT),
            *map(str, args),
            "--binary",
            str(binary),
            "--scratch-dir",
            str(scratch),
        ],
        env={**os.environ, "OPENBLAS_NUM_THREADS": "1", **env},
        check=False,
        capture_output=True,
        text=True,
    )


def fixture_dirs(root):
    base, target, patch, scratch = (root / name for name in ("base", "target", "patch", "scratch"))
    write_mesh(base, "base")
    write_mesh(target, "target")
    scratch.mkdir()
    return base, target, patch, scratch


def tree_bytes(root):
    return {file.name: file.read_bytes() for file in root.iterdir()}


@pytest.fixture(scope="module")
def stub_patch(tmp_path_factory):
    root = tmp_path_factory.mktemp("wrapper-stub")
    stub = root / "topology-stub"
    stub.write_text(
        f"#!{sys.executable}\n"
        """import json, os, sys
from pathlib import Path
if sys.argv[1] == 'encode':
    base, target, pairing, patch = map(Path, sys.argv[2:])
    assert pairing.stat().st_size == 20
    assert pairing.parent.parent.name == 'scratch'
    patch.write_text(json.dumps({
        name: (target / name).read_bytes().hex() for name in ('faces', 'owner', 'neighbour')
    }))
else:
    base, patch, result = map(Path, sys.argv[2:])
    result.mkdir()
    for name, data in json.loads(patch.read_text()).items():
        (result / name).write_bytes(bytes.fromhex(data))
        if os.environ.get('STUB_PARTIAL_FAILURE'):
            sys.exit(3)
    if os.environ.get('STUB_WRONG_TOPOLOGY'):
        (result / 'faces').write_bytes(b'wrong')
"""
    )
    stub.chmod(0o755)
    base, target, patch, scratch = fixture_dirs(root)
    result = cli("encode", base, target, patch, binary=stub, scratch=scratch)
    assert result.returncode == 0, result.stdout + result.stderr
    assert not list(scratch.iterdir())
    return base, target, patch, stub


@pytest.fixture
def case(tmp_path, stub_patch):
    old_base, target, old_patch, stub = stub_patch
    base, patch, output, scratch = (tmp_path / n for n in ("base", "patch", "out", "scratch"))
    shutil.copytree(old_base, base)
    shutil.copytree(old_patch, patch)
    scratch.mkdir()
    return base, target, patch, output, stub, scratch


def test_restores_exact_inventory_and_bytes(case):
    base, target, patch, output, stub, scratch = case
    result = cli("decode", base, patch, output, binary=stub, scratch=scratch)
    assert result.returncode == 0, result.stdout + result.stderr
    assert tree_bytes(output) == tree_bytes(target)
    assert (patch / "raw-00000000.bin").read_bytes() == (target / "boundary").read_bytes()
    assert not list(scratch.iterdir())


@pytest.mark.parametrize("side", ["base", "target"])
def test_encode_requires_boundary_before_starting_stages(tmp_path, side):
    base, target, patch, scratch = fixture_dirs(tmp_path)
    (tmp_path / side / "boundary").unlink()

    result = cli("encode", base, target, patch, binary=sys.executable, scratch=scratch)

    assert result.returncode != 0
    assert f"{side}: missing required polyMesh files: ['boundary']" in result.stderr
    assert result.stdout == ""
    assert not patch.exists()
    assert not list(scratch.iterdir())


@pytest.mark.parametrize(
    ("change", "message"),
    [
        ("wrong base", "base: identity mismatch"),
        ("missing base file", "base: file list mismatch"),
        ("extra base file", "base: file list mismatch"),
        ("bad component", "patch: identity mismatch"),
        ("missing component", "patch: file list mismatch"),
        ("extra component", "patch: file list mismatch"),
        ("bad manifest", "manifest checksum mismatch"),
        ("unsafe name", "unsafe flat filename"),
        ("subdir", "without links or subdirectories"),
        ("symlink", "without links or subdirectories"),
        ("hardlink", "without links or subdirectories"),
    ],
)
def test_rejects_invalid_base_or_patch(case, change, message):
    base, _, patch, output, stub, scratch = case
    component = patch / "points.delta"
    manifest = patch / "manifest.json"
    if change == "wrong base":
        (base / "dropped").write_bytes(b"different")
    elif change == "missing base file":
        (base / "dropped").unlink()
    elif change == "extra base file":
        (base / "extra").touch()
    elif change == "bad component":
        raw = component.read_bytes()
        component.write_bytes(bytes([raw[0] ^ 1]) + raw[1:])
    elif change == "missing component":
        component.unlink()
    elif change == "extra component":
        (patch / "extra").touch()
    elif change == "bad manifest":
        manifest.write_bytes(manifest.read_bytes() + b"\n")
    elif change == "unsafe name":
        body = json.loads(manifest.read_bytes())["manifest"]
        body["target"]["../escape"] = body["target"].pop("new \u00b5.dat")
        raw = (json.dumps(body, sort_keys=True, separators=(",", ":")) + "\n").encode()
        envelope = {"manifest": body, "sha256": hashlib.sha256(raw).hexdigest()}
        manifest.write_text(json.dumps(envelope, sort_keys=True, separators=(",", ":")) + "\n")
    elif change == "subdir":
        (base / "nested").mkdir()
    elif change == "symlink":
        component.unlink()
        component.symlink_to(base / "points")
    elif change == "hardlink":
        os.link(component, patch / "link")
    result = cli("decode", base, patch, output, binary=stub, scratch=scratch)
    assert result.returncode != 0
    assert message in result.stderr
    assert not output.exists()
    assert not list(scratch.iterdir())


@pytest.mark.parametrize("failure", ["STUB_PARTIAL_FAILURE", "STUB_WRONG_TOPOLOGY"])
def test_failed_decode_never_publishes_and_cleans_temps(case, failure):
    base, _, patch, output, stub, scratch = case
    result = cli("decode", base, patch, output, binary=stub, scratch=scratch, **{failure: "1"})
    assert result.returncode != 0
    assert not output.exists()
    assert set(output.parent.iterdir()) == {base, patch, scratch}
    assert not list(scratch.iterdir())


def test_refuses_existing_patch_and_output(case):
    base, target, patch, output, stub, scratch = case
    original = tree_bytes(patch)
    result = cli("encode", base, target, patch, binary=stub, scratch=scratch)
    assert result.returncode != 0
    assert "output already exists" in result.stderr
    assert tree_bytes(patch) == original
    output.mkdir()
    (output / "keep").write_bytes(b"keep this")
    result = cli("decode", base, patch, output, binary=stub, scratch=scratch)
    assert result.returncode != 0
    assert "output already exists" in result.stderr
    assert tree_bytes(output) == {"keep": b"keep this"}


@pytest.mark.skipif(not RUST.is_file(), reason="release Rust topology example is not built")
def test_round_trip_with_rust_example(tmp_path):
    base, target, patch, scratch = fixture_dirs(tmp_path)
    expected = tree_bytes(target)
    result = cli("encode", base, target, patch, binary=RUST, scratch=scratch)
    assert result.returncode == 0, result.stdout + result.stderr
    assert not list(scratch.iterdir())
    target.rename(tmp_path / "target-not-in-original-location")
    output = tmp_path / "out"
    result = cli("decode", base, patch, output, binary=RUST, scratch=scratch)
    assert result.returncode == 0, result.stdout + result.stderr
    assert tree_bytes(output) == expected
    assert not list(scratch.iterdir())
