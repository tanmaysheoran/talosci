import json
import struct
from math import sin

import pytest
from talos_ci import TalosRepository
from talos_ci.remote.transfer import layout_chunk_hashes
from test_cli_worktree_history import cli, data

ENCODING = "adaptive-streams-v1"


def field(edit):
    rows = []
    for i in range(40_000):
        shift = 0.25 if edit * 1_000 <= i < edit * 1_000 + 40 else 0.0
        rows.append(struct.pack("<3f", sin(i * 0.001) + shift, i * 0.0005, i % 89))
    return b"SOLVER RESULT v1\n" + b"".join(rows)


@pytest.fixture
def source(tmp_path, monkeypatch):
    monkeypatch.setenv("TALOS_CONFIG_DIR", str(tmp_path / "global"))
    root = TalosRepository.init(tmp_path / "source", offline=True).root
    cli(root, "config", "codec.adaptive", "true")
    return root


def save(root, bytes_, message):
    (root / "case.sim").write_bytes(bytes_)
    cli(root, "add", "case.sim")
    cli(root, "commit", "-m", message)


def test_separated_layouts_are_reported_verified_and_listed(source):
    save(source, field(0), "first")
    report = data(source, "mesh", "inspect", "case.sim", "--json")
    assert report["encoding"] == ENCODING
    assert report["total_codec_bytes"] > 0
    shown = cli(source, "mesh", "inspect", "case.sim").stdout
    assert ENCODING in shown and "before CAS framing" in shown
    cli(source, "mesh", "verify", "case.sim")
    cli(source, "fsck")

    repo = TalosRepository.open(source)
    layout = json.loads(repo.export_raw_blob("layout", report["content_hash"]))
    chunks = layout_chunk_hashes(layout)
    assert len(chunks) == sum(layout[s]["chunk_count"] for s in ("recipe", "framing", "content"))
    assert all(repo.has_raw_blob("chunk", chunk) for chunk in chunks)


@pytest.mark.parametrize("lazy", [False, True])
def test_separated_layouts_reach_clones_and_old_revisions(source, tmp_path, lazy):
    revisions = [field(0), field(20)]
    for i, content in enumerate(revisions):
        save(source, content, f"revision {i}")
    url = f"file://{tmp_path / 'remote'}"
    cli(source, "remote", "add", "origin", url)
    cli(source, "push", "origin", "main")
    clone = tmp_path / "clone"
    cli(tmp_path, "clone", url, str(clone), *(["--lazy"] if lazy else []))
    if lazy:
        cli(clone, "hydrate")
    assert (clone / "case.sim").read_bytes() == revisions[1]
    assert data(clone, "mesh", "inspect", "case.sim", "--json")["encoding"] == ENCODING
    cli(clone, "fsck")
    first = data(clone, "log", "--json")[-1]
    cli(clone, "checkout", first.get("snapshot_id") or first["id"])
    assert (clone / "case.sim").read_bytes() == revisions[0]
