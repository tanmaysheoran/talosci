import os

import pytest
from talos_ci.remote import push_remote
from talos_ci.remote.http import RemoteHttpError
from test_batch_publication import TRACKING, _client, _source


@pytest.mark.skipif(os.name != "posix", reason="executable mode requires POSIX")
@pytest.mark.parametrize("preflight", ["0", "1"])
def test_locked_mode_change_is_not_published(tmp_path, monkeypatch, preflight):
    monkeypatch.setenv("TALOS_PUBLICATION_PREFLIGHT", preflight)
    client, host, _ = _client(tmp_path, monkeypatch)
    source, old = _source(tmp_path / "src")
    push_remote(source, s3_client=client)
    host.lock("a", owner="other")
    (source.root / "a").chmod(0o755)
    source.add(["a"])
    new = source.commit("make executable")

    def entry(tip):
        return next(e for e in source.snapshot_tree(tip)["entries"] if e["path"] == "a")

    assert entry(old)["artifact_id"] == entry(new)["artifact_id"]
    assert entry(old)["mode"] != entry(new)["mode"]
    with pytest.raises(RemoteHttpError, match="423"):
        push_remote(source, s3_client=client)
    assert host.get_ref("refs/heads/main") == source.get_ref(TRACKING) == old
    assert host.audit_verify()["valid"]


@pytest.mark.parametrize("preflight", ["0", "1"])
@pytest.mark.parametrize("event", ["audit", "notification"])
def test_legacy_failure_after_update_reports_committed_branch(
    tmp_path, monkeypatch, preflight, event
):
    from talos_ci import TalosRepository
    from talos_ci.server import pulls

    monkeypatch.setenv("TALOS_PUBLICATION_PREFLIGHT", preflight)
    client, host, calls = _client(tmp_path, monkeypatch)
    monkeypatch.setenv("TALOS_TRANSFER_MODE", "legacy")
    source, tip = _source(tmp_path / "src")

    def fail(*args, **kwargs):
        raise RuntimeError("private server failure")

    if event == "audit":
        monkeypatch.setattr(TalosRepository, "record_push", fail)
    else:
        monkeypatch.setattr(pulls, "on_branch_updated", fail)
    with pytest.raises(RemoteHttpError) as error:
        push_remote(source, s3_client=client)
    assert host.get_ref("refs/heads/main") == tip
    assert source.get_ref(TRACKING) is None
    assert calls.count(("PUT", "/v1/repos/wing/refs")) == 1
    assert host.audit_verify()["valid"]
    assert error.value.status_code == 500
    assert "branch update succeeded" in error.value.detail
    assert "Fetch" in error.value.detail
    assert "private server failure" not in error.value.detail


@pytest.mark.parametrize("preflight", ["0", "1"])
@pytest.mark.parametrize("kind", ["branch", "lease", "tag"])
def test_hosted_commit_reconfirms_inherited_lazy_content(
    tmp_path, monkeypatch, preflight, kind
):
    from talos_ci import TalosRepository
    from talos_ci.server import sync
    from test_publish_once import TOPIC, _keys, _push, _stored, _tag
    from test_storage_durability import _commit, _server, _upload

    monkeypatch.setenv("TALOS_PUBLICATION_PREFLIGHT", preflight)
    client, repo = _server(tmp_path)
    source = TalosRepository.init(tmp_path / "source")
    first = _commit(source, {"lazy.bin": b"deferred"}, lazy=True)
    tip = _commit(source, {"other": b"next"})
    _upload(client, source, tip)
    assert _push(client, first).status_code == 200
    chunk = _stored(repo, "chunk", _keys(source, first, "lazy.bin")["chunk"])
    original = sync._publication_inventory

    def remove_after_preflight(*args):
        inventory = original(*args)
        chunk.unlink()
        return inventory

    monkeypatch.setattr(sync, "_publication_inventory", remove_after_preflight)
    if kind == "tag":
        response = _tag(client, tip)
    else:
        response = _push(client, tip, expected=first, force=kind == "lease")
    assert not chunk.exists()
    assert response.status_code == 422, response.text
    assert repo.get_ref(TOPIC) == first
    assert not repo.tag_list()


@pytest.mark.parametrize("preflight", ["0", "1"])
@pytest.mark.parametrize("force", [False, True])
def test_path_locked_by_another_writer_after_the_lock_check(
    tmp_path, monkeypatch, preflight, force
):
    from talos_ci.server import sync
    from test_publish_once import TOPIC, _push
    from test_storage_durability import _commit, _seed, _server, _upload

    monkeypatch.setenv("TALOS_PUBLICATION_PREFLIGHT", preflight)
    client, repo = _server(tmp_path)
    source, first = _seed(tmp_path / "source")
    tip = _commit(source, {"a.txt": b"next"})
    _upload(client, source, tip)
    assert _push(client, first).status_code == 200
    original = sync.enforce_locks

    def lock_after_check(*args):
        original(*args)
        repo.lock("a.txt", owner="competing")

    monkeypatch.setattr(sync, "enforce_locks", lock_after_check)
    response = _push(client, tip, expected=first, force=force)
    assert response.status_code == 423, response.text
    assert repo.get_ref(TOPIC) == first
    assert len(repo.reflog("topic")) == 1


@pytest.mark.parametrize("preflight", ["0", "1"])
@pytest.mark.parametrize("kind", ["branch", "lease", "tag"])
def test_reference_receipt_failure_after_commit(tmp_path, monkeypatch, preflight, kind):
    import sqlite3
    from contextlib import closing

    from talos_ci import TalosRepository
    from test_publish_once import TOPIC, _push, _tag
    from test_storage_durability import _commit, _seed, _server, _upload

    monkeypatch.setenv("TALOS_PUBLICATION_PREFLIGHT", preflight)
    client, repo = _server(tmp_path)
    source, first = _seed(tmp_path / "source")
    tip = _commit(source, {"a.txt": b"new"})
    _upload(client, source, tip)
    assert _push(client, first).status_code == 200
    with closing(sqlite3.connect(repo.root / ".talos/index.sqlite")) as db:
        db.execute(
            "CREATE TRIGGER fail_receipt BEFORE DELETE ON pending_audit_events "
            "BEGIN SELECT RAISE(ABORT, 'private receipt failure'); END"
        )
        if kind == "tag":
            response = _tag(client, tip)
            reference = "refs/tags/v1"
        else:
            response = _push(client, tip, expected=first, force=kind == "lease")
            reference = TOPIC
        assert repo.get_ref(reference) == tip
        assert db.execute("SELECT count(*) FROM pending_audit_events").fetchone() == (1,)
        assert response.status_code == 500, response.text
        assert "Fetch" in response.json()["detail"]
        assert "private receipt failure" not in response.text
        db.execute("DROP TRIGGER fail_receipt")
        recovered = TalosRepository.open(repo.root)
        assert db.execute("SELECT count(*) FROM pending_audit_events").fetchone() == (0,)
    assert recovered.get_ref(reference) == tip
    assert len(recovered.reflog(reference)) == (1 if kind == "tag" else 2)
    assert recovered.audit_verify()["valid"]


@pytest.mark.parametrize("preflight", ["0", "1"])
def test_leased_update_rolls_back_with_its_rewrite_record(tmp_path, monkeypatch, preflight):
    import sqlite3
    from contextlib import closing

    from test_publish_once import TOPIC, _push
    from test_storage_durability import _commit, _seed, _server, _upload

    monkeypatch.setenv("TALOS_PUBLICATION_PREFLIGHT", preflight)
    client, repo = _server(tmp_path)
    source, first = _seed(tmp_path / "source")
    tip = _commit(source, {"a.txt": b"next"})
    _upload(client, source, tip)
    assert _push(client, tip).status_code == 200
    before = repo.reflog("topic")
    with closing(sqlite3.connect(repo.root / ".talos/index.sqlite")) as db:
        db.execute(
            "CREATE TRIGGER refuse_rewrite BEFORE INSERT ON rewrite_map "
            "BEGIN SELECT RAISE(ABORT, 'write failed'); END"
        )
        response = _push(client, first, expected=tip, force=True)
        assert response.status_code >= 400
        assert repo.get_ref(TOPIC) == tip
        assert repo.reflog("topic") == before
        assert db.execute("SELECT count(*) FROM pending_audit_events").fetchone() == (0,)
        db.execute("DROP TRIGGER refuse_rewrite")
        assert _push(client, first, expected=tip, force=True).status_code == 200
        assert db.execute("SELECT count(*) FROM rewrite_map").fetchone() == (1,)
    assert repo.get_ref(TOPIC) == first
    assert repo.audit_verify()["valid"]


@pytest.mark.parametrize("preflight", ["0", "1"])
def test_repeating_a_push_repairs_absent_history_and_refuses_corruption(
    tmp_path, monkeypatch, preflight
):
    from talos_ci.remote import push_remote
    from test_publish_once import _keys, _stored
    from test_storage_durability import _commit
    from test_transfer_matrix import open_site, publish_seed

    site = open_site(tmp_path, monkeypatch, preflight=preflight)
    source, first = publish_seed(tmp_path, site)
    source.branch_create("side")
    _commit(source, {"wing.txt": b"left\n"}, "left")
    source.checkout("side")
    _commit(source, {"side.txt": b"right\n"}, "right")
    source.checkout("main")
    source.merge("side")
    tip = source.get_ref("refs/heads/main")
    assert len(source.collect_sync_inventory(tip)["snapshots"]) == 4

    def push():
        report = push_remote(source, s3_client=site.client)
        return {name: count for name, count in report.items() if name.endswith("_transferred")}

    assert push()["objects_transferred"] > 0
    unchanged = {f"{name}_transferred": 0 for name in ("objects", "layouts", "chunks", "bytes")}
    assert push() == unchanged
    old = _keys(source, first, "wing.txt")
    for kind in ("chunk", "object"):
        stored = _stored(site.repo, kind, old[kind])
        original = stored.read_bytes()
        stored.unlink()
        assert push() == unchanged | {
            f"{kind}s_transferred": 1, "bytes_transferred": len(original)
        }
        assert stored.read_bytes() == original
    log = site.repo.reflog("main")
    for kind, key in old.items():
        stored = _stored(site.repo, kind, key)
        original = stored.read_bytes()
        stored.unlink()
        stored.write_bytes(original[:-1] + bytes([original[-1] ^ 1]))
        with pytest.raises(RuntimeError):
            push()
        assert site.repo.get_ref("refs/heads/main") == tip
        assert site.repo.reflog("main") == log
        stored.write_bytes(original)
    assert push() == unchanged


@pytest.mark.parametrize("preflight", ["0", "1"])
@pytest.mark.parametrize("kind", ["chunk", "layout", "object"])
def test_unreadable_data_is_neither_indexed_nor_named(
    tmp_path, monkeypatch, caplog, preflight, kind
):
    import sqlite3
    from contextlib import closing

    from test_publish_once import TOPIC, _keys, _push, _stored, _tag
    from test_storage_durability import _assert_sanitized, _seed, _server, _upload

    monkeypatch.setenv("TALOS_PUBLICATION_PREFLIGHT", preflight)
    client, repo = _server(tmp_path)
    source, tip = _seed(tmp_path / "source")
    _upload(client, source, tip)

    def indexed():
        with closing(sqlite3.connect(repo.root / ".talos/index.sqlite")) as db:
            return {row[0] for row in db.execute("SELECT id FROM snapshots")}

    stored = _stored(repo, kind, _keys(source, tip, "a.txt")[kind])
    stored.chmod(0)
    try:
        for response in (_push(client, tip), _tag(client, tip)):
            if kind == "chunk":
                _assert_sanitized(response, caplog, tmp_path)
            else:
                assert response.status_code == 422, response.text
    finally:
        stored.chmod(0o600)
    assert repo.get_ref(TOPIC) is None
    assert not repo.tag_list()
    assert not indexed()
    assert _push(client, tip).status_code == 200
    assert indexed() == {tip}


@pytest.mark.parametrize(("count", "length"), [(65_537, 8), (3_100, 3_000)])
def test_a_history_with_too_many_paths_to_list_is_still_checked(
    tmp_path, monkeypatch, count, length
):
    import json

    from talos_ci.server import publication
    from test_publish_once import _load, _rewrite, _store
    from test_storage_durability import _seed

    repo, tip = _seed(tmp_path / "repo")
    tree = _load(repo, _load(repo, tip)["tree_id"])
    names = ("/".join([f"{n:08}", *["p" * 200] * (length // 201)]) for n in range(count))
    tree["entries"] = [tree["entries"][0] | {"path": name} for name in names]
    wide = _rewrite(repo, tip, tree_id=_store(repo, tree), parents=[tip])
    preflight = json.loads(repo._native._preflight_publication_json(wide))
    assert preflight["paths"] is None and preflight["missing"] is None
    checked = []
    monkeypatch.setattr(publication, "safe_path", lambda _, path: checked.append(path))
    publication.verified_inventory(repo, wide)
    assert set(checked) == {entry["path"] for entry in tree["entries"]} | {"a.txt", "b.bin"}
