import errno
import json
import os
import random
import struct
import subprocess
import sys

import pytest
from talos_ci import TalosRepository

MESH = "constant/polyMesh"
POINTS = 12_000
ROLES = ("points", "faces", "owner", "neighbour")
FSCK = """
import sys
from talos_ci._native import NativeRepo
limit = int(sys.argv[2])
if limit:
    import resource
    import signal
    signal.signal(signal.SIGXFSZ, signal.SIG_IGN)
    resource.setrlimit(resource.RLIMIT_FSIZE, (limit, limit))
print(NativeRepo.fsck_json(sys.argv[1]))
"""


def foam(name, kind, payload, note):
    mode = "ascii" if name == "boundary" else "binary"
    head = (
        f"FoamFile {{ version 2.0; format {mode}; class {kind}; "
        f'arch "LSB;label=32;scalar=64"; object {name}; }}\n'
    )
    return head.encode() + payload + f"\n// {note}\n".encode()


def words(values):
    return f"{len(values)}\n(".encode() + struct.pack(f"<{len(values)}i", *values) + b")"


def write_mesh(directory, target):
    noise = random.Random(42)
    vertices = [
        tuple(axis + noise.random() * 0.2 for axis in (p, p % 4 % 2, p % 4 // 2))
        for p in range(POINTS)
    ]
    cells = POINTS - 3
    point_ids, cell_ids = list(range(POINTS)), list(range(cells))
    if target:
        noise.shuffle(point_ids)
        noise.shuffle(cell_ids)
    faces, owner, neighbour = [], [], []
    for c in range(cells - 1):
        face = (c + 1, c + 2, c + 3)
        first, second = cell_ids[c], cell_ids[c + 1]
        faces.append(face if first < second else face[::-1])
        owner.append(min(first, second))
        neighbour.append(max(first, second))
    faces.append((0, 2, 1))
    owner.append(cell_ids[0])
    for c in range(cells):
        faces += [(c, c + 1, c + 3), (c, c + 3, c + 2)]
        owner += [cell_ids[c]] * 2
    faces.append((cells, cells + 1, cells + 2))
    owner.append(cell_ids[-1])
    faces = [tuple(point_ids[v] for v in face) for face in faces]
    vertices = [vertex for _, vertex in sorted(zip(point_ids, vertices, strict=True))]
    coordinates = b"".join(struct.pack("<3d", *vertex) for vertex in vertices)
    offsets = list(range(0, 3 * len(faces) + 1, 3))
    boundary = (
        f"1\n(wall {{ type wall; startFace {len(neighbour)}; "
        f"nFaces {len(owner) - len(neighbour)}; }})"
    )
    payloads = {
        "points": ("vectorField", f"{POINTS}\n(".encode() + coordinates + b")"),
        "faces": (
            "faceCompactList",
            words(offsets) + b"\n" + words([v for face in faces for v in face]),
        ),
        "owner": ("labelList", words(owner)),
        "neighbour": ("labelList", words(neighbour)),
        "boundary": ("polyBoundaryMesh", boundary.encode()),
    }
    directory.mkdir(parents=True, exist_ok=True)
    for name, (kind, payload) in payloads.items():
        (directory / name).write_bytes(foam(name, kind, payload, "target" if target else "base"))


def snapshot(root):
    return {
        path.relative_to(root): path.read_bytes() if path.is_file() else None
        for path in root.rglob("*")
    }


def fsck(root, temporary, limit=0):
    temporary = str(temporary)
    return subprocess.run(
        [sys.executable, "-c", FSCK, str(root), str(limit)],
        env={**os.environ, "TMPDIR": temporary, "TMP": temporary, "TEMP": temporary},
        cwd=root.parent,
        check=False,
        capture_output=True,
        text=True,
        timeout=120,
    )


@pytest.fixture
def temporary(tmp_path):
    directory = tmp_path / "temporary"
    directory.mkdir()
    return directory


@pytest.fixture
def mesh_repo(cli, tmp_path):
    root = tmp_path / "repo"
    cli(tmp_path, "init", root, "--offline")
    cli(root, "config", "codec.polymesh_delta", "true")
    for target in (False, True):
        write_mesh(root / MESH, target)
        added = TalosRepository.open(root).add([MESH])
        cli(root, "commit", "-m", "mesh")
    encodings = {row["path"].split("/")[-1]: row for row in added}
    assert all(encodings[role]["encoding"] == "polymesh-delta-v1" for role in ROLES)
    return root, encodings


@pytest.mark.skipif(os.name != "posix", reason="Needs POSIX file size limits")
def test_raw_verification_fits_below_the_payload_size(cli, tmp_path, temporary):
    root = tmp_path / "repo"
    cli(tmp_path, "init", root, "--offline")
    payload = random.Random(3).randbytes(6 << 20)
    (root / "model.bin").write_bytes(payload)
    cli(root, "add", "model.bin")
    cli(root, "commit", "-m", "raw")
    limit = 2 << 20
    assert (root / ".talos/index.sqlite").stat().st_size < limit < len(payload)
    before = snapshot(root)
    result = fsck(root, temporary, limit)
    assert result.returncode == 0, result.stderr
    assert not json.loads(result.stdout)["errors"]
    assert snapshot(root) == before
    assert not list(temporary.iterdir())


@pytest.mark.skipif(
    not hasattr(os, "geteuid") or os.geteuid() == 0, reason="Needs enforced file permissions"
)
def test_topology_scratch_stays_outside_a_read_only_store(mesh_repo, temporary):
    root, _ = mesh_repo
    before = snapshot(root)
    store = root / ".talos/store"
    store.chmod(0o500)
    try:
        result = fsck(root, temporary)
    finally:
        store.chmod(0o700)
    assert result.returncode == 0, result.stderr
    assert not json.loads(result.stdout)["errors"]
    assert snapshot(root) == before
    assert not list(temporary.iterdir())


@pytest.mark.skipif(os.name != "posix", reason="Needs POSIX file size limits")
def test_partial_scratch_writes_are_reported_per_layout_without_residue(mesh_repo, temporary):
    root, encodings = mesh_repo
    index = (root / ".talos/index.sqlite").stat().st_size
    wal = root / ".talos/index.sqlite-wal"
    if wal.exists():
        index = max(index, wal.stat().st_size)
    limit = index + 4096
    assert limit < (root / MESH / "faces").stat().st_size
    before = snapshot(root)
    result = fsck(root, temporary, limit)
    assert result.returncode == 0, result.stderr
    errors = json.loads(result.stdout)["errors"]
    for role in ("faces", "owner", "neighbour"):
        label = f"layout {encodings[role]['content_hash']}"
        assert any(
            error.startswith(label)
            and "insufficient scratch space" in error
            and f"(os error {errno.EFBIG})" in error
            for error in errors
        ), (role, errors)
    assert all(error.startswith("layout ") for error in errors)
    assert snapshot(root) == before
    assert not list(temporary.iterdir())


@pytest.mark.parametrize("place", ["scratch", ".talos/scratch"])
def test_temporary_directory_inside_the_repository_is_refused(cli, tmp_path, place):
    root = tmp_path / "repo"
    cli(tmp_path, "init", root, "--offline")
    inside = root / place
    inside.mkdir()
    before = snapshot(root)
    result = fsck(root, inside)
    assert result.returncode != 0
    assert "inside the repository being checked" in result.stderr
    assert snapshot(root) == before


def test_linked_worktree_check_refuses_scratch_in_the_main_worktree(cli, tmp_path):
    root, linked = tmp_path / "repo", tmp_path / "linked"
    cli(tmp_path, "init", root, "--offline")
    (root / "a.txt").write_text("a\n")
    cli(root, "add", "a.txt")
    commit = json.loads(cli(root, "commit", "-m", "a", "--json"))["snapshot_id"]
    cli(root, "worktree", "add", linked, commit, "--detach")
    inside = root / "scratch"
    inside.mkdir()
    before = snapshot(root)
    result = fsck(linked, inside)
    assert result.returncode != 0
    assert "inside the repository being checked" in result.stderr
    assert snapshot(root) == before


def test_shared_lazy_chunks_stay_required_and_promised_parents_stay_deferred(cli, tmp_path):
    source, storage, lazy, shallow = (
        tmp_path / name for name in ("source", "storage", "lazy", "shallow")
    )
    cli(tmp_path, "init", source)
    payload = bytes(range(256))
    (source / "lazy.bin").write_bytes(payload)
    (source / "eager.bin").write_bytes(payload)
    cli(source, "add", "--lazy", "lazy.bin")
    cli(source, "add", "eager.bin")
    first = json.loads(cli(source, "commit", "-m", "shared", "--json"))["snapshot_id"]
    (source / "later.txt").write_text("later\n")
    cli(source, "add", "later.txt")
    cli(source, "commit", "-m", "later")
    cli(source, "remote", "add", "origin", storage)
    cli(source, "push")

    cli(tmp_path, "clone", storage, shallow, "--depth", "1")
    before = snapshot(shallow)
    report = json.loads(cli(shallow, "fsck", "--json"))
    assert not report["errors"]
    assert any(first in item and "parent of" in item for item in report["deferred"])
    assert snapshot(shallow) == before

    cli(tmp_path, "clone", storage, lazy, "--lazy")
    report = json.loads(cli(lazy, "fsck", "--json"))
    assert not report["errors"] and not report["deferred"]
    chunk = next(
        path
        for path in (lazy / ".talos/store/chunks").rglob("*.chk")
        if path.read_bytes().endswith(payload)
    )
    chunk.unlink()
    before = snapshot(lazy)
    report = json.loads(cli(lazy, "fsck", "--json", error="errors"))
    assert any(chunk.stem in error for error in report["errors"])
    assert not report["deferred"]
    assert snapshot(lazy) == before
