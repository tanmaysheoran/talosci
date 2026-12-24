import json
import sys
from hashlib import sha256
from pathlib import Path

import pytest

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "research/benchmarks"))

from transfer_limits.generation import matches, seal

GENERATION = "repo-A:7"
TIP, PARENT, SHARED, LAZY = ("0" * 64, "1" * 64, "2" * 64, "3" * 64)


@pytest.fixture
def closure():
    inventory = {
        "snapshot_id": TIP,
        "snapshots": [TIP, PARENT],
        "objects": [TIP, PARENT, SHARED],
        "layouts": [SHARED],
        "chunks": [SHARED, LAZY],
        "lazy_chunks": [LAZY],
    }
    frames = [
        ("object", TIP, b"tip"),
        ("object", PARENT, b"parent"),
        ("object", SHARED, b"artifact"),
        ("layout", SHARED, b"layout encoding one"),
        ("chunk", SHARED, b"eager chunk"),
        ("chunk", LAZY, b"lazy chunk"),
    ]
    return inventory, frames


def test_seal_is_canonical_and_keeps_typed_encoded_identities(closure):
    inventory, frames = closure
    index, anchor = seal(GENERATION, inventory, (frame for frame in frames))
    reordered = {
        field: list(reversed(value)) if isinstance(value, list) else value
        for field, value in reversed(inventory.items())
    }
    assert seal(GENERATION, reordered, reversed(frames)) == (index, anchor)
    assert anchor == sha256(index).hexdigest()
    assert matches(index, anchor, GENERATION, reordered)
    members = {(kind, key): digest for kind, key, digest in json.loads(index)["members"]}
    assert members == {(kind, key): sha256(frame).hexdigest() for kind, key, frame in frames}
    assert members["layout", SHARED] != SHARED


@pytest.mark.parametrize("case", ["missing", "duplicate", "extra", "wrong-kind", "empty"])
def test_seal_requires_exact_typed_closure_including_lazy_chunks(closure, case):
    inventory, frames = closure
    kind, key, frame = frames[-1]
    invalid_frames = {
        "missing": frames[:-1],
        "duplicate": [*frames, (kind, key, frame)],
        "extra": [*frames, ("object", "9" * 64, b"outside closure")],
        "wrong-kind": [*frames[:-1], ("layout", key, frame)],
        "empty": [*frames[:-1], (kind, key, b"")],
    }
    with pytest.raises(ValueError):
        seal(GENERATION, inventory, iter(invalid_frames[case]))


@pytest.mark.parametrize(
    ("field", "value"),
    [
        ("snapshots", [PARENT]),
        ("objects", [TIP, SHARED]),
        ("chunks", [SHARED, LAZY, LAZY]),
        ("layouts", ["G" * 64]),
        ("lazy_chunks", [TIP]),
    ],
)
def test_inconsistent_inventory_is_refused(closure, field, value):
    inventory, frames = closure
    index, anchor = seal(GENERATION, inventory, frames)
    invalid = {**inventory, field: value}
    with pytest.raises(ValueError):
        seal(GENERATION, invalid, frames)
    assert not matches(index, anchor, GENERATION, invalid)


def test_matches_binds_generation_scope_tip_and_hydration(closure):
    inventory, frames = closure
    index, anchor = seal(GENERATION, inventory, frames)
    for generation in ("", "repo-A:8", "repo-B:7"):
        assert not matches(index, anchor, generation, inventory)
    with pytest.raises(ValueError):
        seal("", inventory, frames)
    assert not matches(index, anchor, GENERATION, {**inventory, "snapshot_id": PARENT})
    assert not matches(index, anchor, GENERATION, {**inventory, "lazy_chunks": []})
    assert not matches(index, SHARED, GENERATION, inventory)


def test_matches_rejects_damaged_or_incomplete_catalogs(closure):
    inventory, frames = closure
    index, anchor = seal(GENERATION, inventory, frames)
    assert not matches(index[:-1], anchor, GENERATION, inventory)
    assert not matches(b"", anchor, GENERATION, inventory)
    assert not matches(index, "", GENERATION, inventory)

    document = json.loads(index)
    document["members"].pop()
    incomplete = json.dumps(document, sort_keys=True, separators=(",", ":")).encode("ascii")
    assert not matches(incomplete, sha256(incomplete).hexdigest(), GENERATION, inventory)
    with_trailing_bytes = index + b" "
    assert not matches(
        with_trailing_bytes, sha256(with_trailing_bytes).hexdigest(), GENERATION, inventory
    )


@pytest.mark.parametrize("column", [0, 1, 2])
def test_matches_rejects_substituted_typed_keys_and_malformed_digests(closure, column):
    inventory, frames = closure
    index, _ = seal(GENERATION, inventory, frames)
    document = json.loads(index)
    document["members"][0][column] = ("layout", TIP, "not a digest")[column]
    substituted = json.dumps(document, sort_keys=True, separators=(",", ":")).encode("ascii")
    assert not matches(substituted, sha256(substituted).hexdigest(), GENERATION, inventory)


def test_catalog_alone_cannot_detect_an_external_replacement_without_epoch_change(closure):
    inventory, frames = closure
    index, anchor = seal(GENERATION, inventory, frames)
    replaced = [
        (kind, key, b"layout encoding two" if kind == "layout" else frame)
        for kind, key, frame in frames
    ]
    rebuilt, rebuilt_anchor = seal(GENERATION, inventory, replaced)
    assert rebuilt_anchor != anchor
    assert not matches(rebuilt, anchor, GENERATION, inventory)
    assert matches(index, anchor, GENERATION, inventory)


def _repo(tmp_path, monkeypatch):
    pytest.importorskip("fastapi")
    from talos_ci import TalosRepository

    monkeypatch.setenv("TALOS_CONFIG_DIR", str(tmp_path / "config"))
    repo = TalosRepository.init(tmp_path / "work")
    path = repo.root / "payload"
    path.write_bytes(b"historical version")
    entry = repo.add(["payload"])[0]
    first = repo.commit("initial")
    path.write_bytes(b"current version")
    repo.add(["payload"])
    tip = repo.commit("edit")
    return repo, first, tip, entry["artifact_id"]


@pytest.mark.parametrize("kind", ["object", "layout", "chunk"])
@pytest.mark.parametrize("damage", ["missing", "replaced"])
def test_unchanged_tip_and_catalog_can_hide_real_store_damage(tmp_path, monkeypatch, kind, damage):
    repo, first, tip, artifact = _repo(tmp_path, monkeypatch)
    from fastapi import HTTPException
    from talos_ci import blake3_hex
    from talos_ci.remote.transfer import layout_chunk_hashes
    from transfer_limits.study import build, revalidate

    inventory, index, anchor = build(repo, tip, GENERATION)
    content = repo.get_artifact(artifact)["content_hash"]
    layout = repo.export_raw_blob("layout", content)
    (chunk,) = layout_chunk_hashes(json.loads(layout))
    key = {"object": artifact, "layout": blake3_hex(layout), "chunk": chunk}[kind]
    directory, suffix = ("chunks", "chk") if kind == "chunk" else ("objects", "json")
    path = repo.root / ".talos/store" / directory / key[:2] / key[2:4] / f"{key}.{suffix}"
    original = path.read_bytes()
    path.unlink()
    if damage == "replaced":
        path.write_bytes(original[:-1] + bytes([original[-1] ^ 1]))

    assert repo.get_ref("refs/heads/main") == tip
    if kind == "chunk":
        assert repo.collect_sync_inventory(tip) == inventory
    assert matches(index, anchor, GENERATION, inventory)
    with pytest.raises((ValueError, RuntimeError, HTTPException)):
        revalidate(repo, tip, GENERATION, index, anchor)

    path.write_bytes(original)
    assert revalidate(repo, tip, GENERATION, index, anchor) == inventory
    assert repo.read_snapshot_file(first, "payload") == b"historical version"
    assert repo.audit_verify()["valid"]


def test_revalidation_compares_the_independent_anchor_and_complete_index(tmp_path, monkeypatch):
    repo, _, tip, _ = _repo(tmp_path, monkeypatch)
    from transfer_limits.study import build, revalidate, sample

    inventory, index, anchor = build(repo, tip, GENERATION)
    for bad_index, bad_anchor in [(index[:-1], anchor), (index, "0" * 64)]:
        with pytest.raises(ValueError, match="generation changed"):
            revalidate(repo, tip, GENERATION, bad_index, bad_anchor)
    for reverse in (True, False):
        row = sample(repo, tip, GENERATION, inventory, index, anchor, reverse=reverse)
        assert row["order"] == (
            ["revalidate", "preflight"] if reverse else ["preflight", "revalidate"]
        )
        for name in [*row["order"], "lookup_only", "confirm_only"]:
            assert row[name]["wall_ns"] > 0
            assert row[name]["cpu_ns"] >= 0


@pytest.mark.skipif(sys.platform != "linux", reason="Linux memory counters")
def test_branching_study_reopens_the_verified_generation_and_removes_scratch(
    tmp_path, monkeypatch, capsys
):
    import tempfile

    pytest.importorskip("fastapi")
    from transfer_limits.study import exercise

    monkeypatch.setattr(tempfile, "tempdir", str(tmp_path))
    exercise(branching=True, blocks=1)
    setup, pair, verified = map(json.loads, capsys.readouterr().out.splitlines())
    assert [setup["event"], pair["event"], verified["event"]] == ["setup", "pair", "verified"]
    assert setup["counts"]["snapshots"] == 51
    assert setup["counts"]["lazy_chunks"] > 0
    assert setup["tip"] == pair["tip"] == verified["tip"]
    assert 0 < setup["index_bytes"] < setup["frame_bytes"]
    assert verified["rebuild"]["wall_ns"] > 0
    assert not list(tmp_path.iterdir())
