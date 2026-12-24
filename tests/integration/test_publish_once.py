import json

import pytest
from talos_ci import TalosRepository, blake3_hex
from talos_ci.remote.transfer import layout_chunk_hashes
from talos_ci.server import publication, sync
from talos_ci.server.workspaces import safe_path
from test_storage_durability import (
    _assert_sanitized,
    _commit,
    _fail_confirmation,
    _seed,
    _server,
    _upload,
)

SWITCH = "TALOS_PUBLICATION_PREFLIGHT"
REFS = "/v1/repos/wing/refs"
TAGS = "/v1/repos/wing/tags"
TOPIC = "refs/heads/topic"
KINDS = ("chunk", "layout", "object")
MISSING_CHUNK = "Push is missing referenced chunk data."


@pytest.fixture
def hosted(tmp_path, monkeypatch):
    monkeypatch.setenv(SWITCH, "1")
    return _server(tmp_path)


def _push(client, target, *, expected=None, branch="topic", force=False):
    body = {
        "branch": branch,
        "expected_old": expected,
        "new": target,
        "force_with_lease": force,
    }
    return client.put(REFS, json=body)


def _tag(client, target):
    return client.put(TAGS, json={"name": "v1", "target": target, "annotation": None})


def _load(repo, key):
    return json.loads(repo.export_raw_blob("object", key))


def _store(repo, value):
    raw = json.dumps(value, separators=(",", ":")).encode()
    key = blake3_hex(raw)
    repo.import_raw_blob("object", key, raw)
    return key


def _rewrite(repo, tip, *, extra=None, **fields):
    snapshot = _load(repo, tip) | fields
    if extra is not None:
        tree = _load(repo, snapshot["tree_id"])
        tree["entries"].append(tree["entries"][0] | extra)
        snapshot["tree_id"] = _store(repo, tree)
    return _store(repo, snapshot)


def _keys(repo, rev, path):
    entry = next(row for row in repo.snapshot_tree(rev)["entries"] if row["path"] == path)
    content = repo.get_artifact(entry["artifact_id"])["content_hash"]
    layout = json.loads(repo.export_raw_blob("layout", content))
    chunk = layout_chunk_hashes(layout)[0]
    return {"object": entry["artifact_id"], "layout": content, "chunk": chunk}


def _stored(repo, kind, key):
    if kind == "layout":
        key = blake3_hex(repo.export_raw_blob(kind, key))
    folder, suffix = ("chunks", "chk") if kind == "chunk" else ("objects", "json")
    return repo.root / ".talos/store" / folder / key[:2] / key[2:4] / f"{key}.{suffix}"


def _observe(monkeypatch):
    collected, checked = [], []
    collect = TalosRepository.collect_sync_inventory

    def record_collection(repo, rev):
        collected.append(rev)
        return collect(repo, rev)

    def record_path(root, path):
        checked.append(path)
        return safe_path(root, path)

    monkeypatch.setattr(TalosRepository, "collect_sync_inventory", record_collection)
    monkeypatch.setattr(publication, "safe_path", record_path)
    return collected, checked


def _history(path):
    repo = TalosRepository.init(path)
    _commit(repo, {"keep.txt": b"one\n", "gone.txt": b"removed\n"}, "first")
    (repo.root / "gone.txt").unlink()
    repo.add(["gone.txt"])
    repo.commit("second")
    return repo, _commit(repo, {"keep.txt": b"two\n", "new.txt": b"new\n"}, "third")


@pytest.mark.parametrize("value", [None, "0", "1"])
def test_switch_selects_the_preflight_for_branches_and_tags(tmp_path, monkeypatch, value):
    if value is None:
        monkeypatch.delenv(SWITCH, raising=False)
    else:
        monkeypatch.setenv(SWITCH, value)
    client, repo = _server(tmp_path)
    source, tip = _seed(tmp_path / "source")
    _upload(client, source, tip)
    collected, checked = _observe(monkeypatch)
    assert _push(client, tip).status_code == 200
    assert _tag(client, tip).status_code == 200
    if value == "1":
        assert not collected
        assert sorted(checked) == ["a.txt", "a.txt", "b.bin", "b.bin"]
    else:
        assert collected == [tip, tip]
        assert not checked
    assert repo.get_ref(TOPIC) == tip
    assert [row["name"] for row in repo.tag_list()] == ["v1"]


def test_each_distinct_historical_path_is_checked_once(tmp_path, monkeypatch):
    repo, tip = _history(tmp_path / "repo")
    expected = sync.verified_inventory(repo, tip)
    collected, checked = _observe(monkeypatch)
    assert publication.verified_inventory(repo, tip) == expected
    assert sorted(checked) == ["gone.txt", "keep.txt", "new.txt"]
    assert not collected


@pytest.mark.parametrize("limit", ["MAX_MEMO_PATHS", "MAX_MEMO_CHARS"])
def test_a_full_path_memo_still_checks_every_entry(tmp_path, monkeypatch, limit):
    repo, tip = _history(tmp_path / "repo")
    monkeypatch.setattr(publication, limit, 0)
    _, checked = _observe(monkeypatch)
    inventory = publication.verified_inventory(repo, tip)
    entries = [
        entry["path"]
        for snapshot in inventory["snapshots"]
        for entry in repo.snapshot_tree(snapshot)["entries"]
    ]
    assert checked == entries
    assert len(entries) > len(set(entries))


@pytest.mark.parametrize(
    "path",
    ["../escape", "./a.txt", "a.txt/", "dir//a.txt", "a\\b", ".talos/config.toml", "link/file"],
)
def test_invalid_path_in_an_old_revision_blocks_publication(tmp_path, hosted, path):
    client, repo = hosted
    (repo.root / "link").symlink_to(tmp_path)
    source, tip = _seed(tmp_path / "source")
    old = _rewrite(source, tip, extra={"path": path})
    target = _rewrite(source, tip, parents=[old])
    _upload(client, source, target)
    for response in (_push(client, target), _tag(client, target)):
        assert response.status_code == 422, response.text
        assert repr(path) in response.json()["detail"]
    assert repo.get_ref(TOPIC) is None
    assert not repo.tag_list()


@pytest.mark.parametrize("damage", ["missing", "corrupt"])
@pytest.mark.parametrize("kind", KINDS)
def test_damaged_old_data_blocks_an_incremental_push(tmp_path, hosted, kind, damage):
    client, repo = hosted
    source, first = _seed(tmp_path / "source")
    _upload(client, source, first)
    assert _push(client, first).status_code == 200
    second = _commit(source, {"a.txt": b"two\n"}, "second")
    _upload(client, source, second)
    stored = _stored(repo, kind, _keys(source, first, "a.txt")[kind])
    original = stored.read_bytes()
    before = repo.reflog("topic")
    stored.unlink()
    if damage == "corrupt":
        stored.write_bytes(original[:-1] + bytes([original[-1] ^ 1]))
    response = _push(client, second, expected=first)
    assert response.status_code == 422, response.text
    if (kind, damage) == ("chunk", "missing"):
        assert response.json()["detail"] == MISSING_CHUNK
    assert repo.get_ref(TOPIC) == first
    assert repo.reflog("topic") == before
    stored.write_bytes(original)
    assert _push(client, second, expected=first).status_code == 200
    assert repo.get_ref(TOPIC) == second


@pytest.mark.parametrize("kind", KINDS)
def test_confirmation_failure_leaves_references_unchanged(
    tmp_path, monkeypatch, caplog, storage_failure, hosted, kind
):
    client, repo = hosted
    source, tip = _seed(tmp_path / "source")
    inventory = _upload(client, source, tip)
    with monkeypatch.context() as patch:
        calls = _fail_confirmation(patch, storage_failure, kind)
        for response in (_push(client, tip), _tag(client, tip)):
            _assert_sanitized(response, caplog, tmp_path)
    assert calls == [(kind, inventory[kind + "s"])] * 2
    assert repo.get_ref(TOPIC) is None
    assert not repo.tag_list()
    assert _push(client, tip).status_code == 200


@pytest.mark.parametrize(("lazy", "eager"), [("a.bin", "z.bin"), ("z.bin", "a.bin")])
def test_lazy_and_eager_uses_of_one_artifact_stay_distinct(tmp_path, monkeypatch, lazy, eager):
    repo = TalosRepository.init(tmp_path / "repo")
    _commit(repo, {lazy: b"shared", "only.bin": b"deferred"}, lazy=True)
    tip = _commit(repo, {eager: b"shared"}, "eager use")
    rows = {row["path"]: row for row in repo.snapshot_tree(tip)["entries"]}
    assert rows[lazy]["artifact_id"] == rows[eager]["artifact_id"]
    assert rows[lazy]["hydration"] != rows[eager]["hydration"]
    expected = repo.collect_sync_inventory(tip)
    calls = _fail_confirmation(monkeypatch, None, after=len(KINDS))
    inventory = publication.verified_inventory(repo, tip)
    assert inventory == expected
    assert inventory["lazy_chunks"] == [_keys(repo, tip, "only.bin")["chunk"]]
    assert calls == [(kind, expected[kind + "s"]) for kind in KINDS]


def test_both_parents_and_derivation_only_data_are_required(tmp_path, hosted):
    client, repo = hosted
    source, base = _seed(tmp_path / "source")
    left = _commit(source, {"a.txt": b"left\n"}, "left")
    side = _commit(source, {"side.txt": b"side\n"}, "side")
    unrelated = _commit(source, {"result.bin": b"derived output"}, "unrelated")
    output = _keys(source, unrelated, "result.bin")
    derivation = _store(
        source,
        {
            "type": "derivation",
            "derivation_key": "1" * 64,
            "stage": "solve",
            "profile": "fast",
            "inputs": {},
            "params": {},
            "solver": {"name": "fixture", "version": "1", "digest": "fixture"},
            "outputs": {"result": output["object"]},
            "metrics": {},
            "compute": {
                "wall_seconds": 0.0,
                "cpu_core_hours": 0.0,
                "peak_ram_mb": 0,
                "mesh_cells": 0,
                "atr_units": 0.0,
            },
            "actor": {"type": "ci", "id": "fixture"},
            "created_at": "2026-12-24T00:00:00Z",
        },
    )
    right = _rewrite(source, side, parents=[base])
    target = _rewrite(source, left, parents=[left, right], derivations=[derivation])
    inventory = _upload(client, source, target)
    assert set(inventory["snapshots"]) == {base, left, right, target}
    assert publication.verified_inventory(repo, target) == inventory
    for chunk in (output["chunk"], _keys(source, side, "side.txt")["chunk"]):
        stored = _stored(repo, "chunk", chunk)
        original = stored.read_bytes()
        stored.unlink()
        response = _push(client, target)
        assert response.status_code == 422, response.text
        assert response.json()["detail"] == MISSING_CHUNK
        stored.write_bytes(original)
    assert repo.get_ref(TOPIC) is None
    assert _push(client, target).status_code == 200
    assert [row["id"] for row in repo.snapshot_derivations(target)] == [derivation]


def test_invalid_targets_and_conflicting_sizes_are_rejected(tmp_path, hosted):
    client, repo = hosted
    source, tip = _seed(tmp_path / "source")
    _upload(client, source, tip)
    artifact = _keys(source, tip, "a.txt")["object"]
    record = _load(repo, artifact)
    resized = _store(repo, record | {"size_bytes": record["size_bytes"] + 1})
    malformed = _rewrite(repo, tip, extra={"path": "z.txt", "artifact_id": resized})
    for target, detail in ((malformed, "layout size"), (artifact, ""), ("0" * 64, "")):
        for response in (_push(client, target), _tag(client, target)):
            assert response.status_code == 422, response.text
            assert detail in response.json()["detail"]
    assert repo.get_ref(TOPIC) is None
    assert not repo.tag_list()


def test_locks_ancestry_and_leases_still_apply(tmp_path, hosted):
    client, repo = hosted
    source, first = _seed(tmp_path / "source")
    second = _commit(source, {"a.txt": b"two\n"}, "second")
    _upload(client, source, second)
    assert _push(client, first).status_code == 200
    repo.lock("a.txt", owner="another")
    assert _push(client, second, expected=first).status_code == 423
    repo.unlock("a.txt", force=True)
    orphan = _rewrite(source, second, parents=[])
    _upload(client, source, orphan)
    assert _push(client, orphan, expected=first).status_code == 409
    assert _push(client, second).status_code == 409
    assert repo.get_ref(TOPIC) == first
    assert _push(client, orphan, expected=first, force=True).status_code == 200
    assert repo.get_ref(TOPIC) == orphan
    assert any(
        row["old_snapshot"] == first and row["operation"] == "remote_force_with_lease"
        for row in repo.reflog("topic")
    )
    assert repo.audit_verify()["valid"]


@pytest.mark.parametrize("event", ["competing", "removed"])
def test_changes_during_path_checks_are_caught_without_a_held_guard(
    tmp_path, monkeypatch, hosted, event
):
    fcntl = pytest.importorskip("fcntl")
    client, repo = hosted
    source, first = _seed(tmp_path / "source")
    rival = _commit(source, {"a.txt": b"rival\n"}, "rival")
    target = _commit(source, {"a.txt": b"target\n"}, "target")
    _upload(client, source, target)
    assert _push(client, first).status_code == 200
    assert _push(client, rival, branch="rival").status_code == 200
    stored = _stored(repo, "chunk", _keys(source, target, "a.txt")["chunk"])
    pending = [event]

    def interrupt(root, path):
        with (repo.root / ".talos/write.lock").open("r+b") as guard:
            fcntl.flock(guard, fcntl.LOCK_EX | fcntl.LOCK_NB)
        if pending:
            pending.pop()
            if event == "competing":
                assert repo.compare_and_swap_branch("topic", first, rival)
            else:
                stored.unlink()
        return safe_path(root, path)

    monkeypatch.setattr(publication, "safe_path", interrupt)
    response = _push(client, target, expected=first)
    assert not pending
    assert response.status_code == (409 if event == "competing" else 422), response.text
    assert repo.get_ref(TOPIC) == (rival if event == "competing" else first)
    assert repo.audit_verify()["valid"]
