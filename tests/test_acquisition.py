import json

import pytest
from talos_ci import TalosRepository
from talos_ci.remote.negotiation import Key
from talos_ci.remote.transfer import download_revision, transfer_report

TRACKING = "refs/remotes/origin/main"


class _Supplier:
    def __init__(self, source):
        self.source = source

    def exists(self, path):
        key = Key.from_backend_key(path)
        return self.source.has_raw_blob(key.kind, key.hex)

    def get(self, path):
        key = Key.from_backend_key(path)
        return self.source.export_raw_blob(key.kind, key.hex)


@pytest.fixture
def source(tmp_path):
    repo = TalosRepository.init(tmp_path / "source")
    (repo.root / "mesh.bin").write_bytes(bytes(range(256)) * 400)
    (repo.root / "note.txt").write_text("first\n")
    repo.add(["mesh.bin", "note.txt"])
    repo.commit("first")
    (repo.root / "note.txt").write_text("second\n")
    (repo.root / "field.bin").write_bytes(bytes(reversed(range(256))) * 300)
    repo.add(["note.txt"])
    repo.add(["field.bin"], lazy=True)
    repo.commit("second")
    return repo


def _receiver(tmp_path, name="receiver"):
    return TalosRepository.init(tmp_path / name)


def _spec(repo, target, **selection):
    return json.dumps(
        {
            "remote": "origin",
            "branch": "main",
            "expected": repo.get_ref(TRACKING),
            "target": target,
            "selection": selection or {"mode": "full"},
        }
    )


def _supply(native, handle, source, page=2):
    while True:
        operation, keys = native._next_requests(handle)
        if operation == "ready":
            return
        if operation == "probe":
            native._accept_probe(handle, [source.has_raw_blob(*key) for key in keys])
        else:
            native._accept_page(
                handle, [(*key, source.export_raw_blob(*key)) for key in keys[:page]]
            )


def _acquire(repo, source, target, **selection):
    native = repo._native
    handle = native._start_acquisition(_spec(repo, target, **selection))
    _supply(native, handle, source)
    return json.loads(native._finish_acquisition(handle))


@pytest.mark.parametrize("lazy", [False, True])
def test_full_reports_match_the_hosted_transfer(tmp_path, source, lazy):
    target = source.resolve_rev("HEAD")
    hosted, paged = _receiver(tmp_path, "hosted"), _receiver(tmp_path, "paged")
    for _ in range(2):
        expected = transfer_report("fetch", "origin", "main", target)
        before = hosted.get_ref(TRACKING)
        download_revision(hosted, _Supplier(source), target, lazy, expected)
        assert hosted.record_remote_ref("origin", "main", before, target)
        assert _acquire(paged, source, target, mode="full", lazy=lazy) == expected
        assert paged.get_ref(TRACKING) == target
        assert [row["id"] for row in paged.log(TRACKING)] == [
            row["id"] for row in hosted.log(TRACKING)
        ]
    inventory = source.collect_sync_inventory(target)
    for kind in ("object", "layout", "chunk"):
        for key in inventory[kind + "s"]:
            assert paged.has_raw_blob(kind, key) == hosted.has_raw_blob(kind, key)
    assert (expected["lazy_chunks_deferred"] > 0) == lazy


def test_subset_then_unshallow_completes_history(tmp_path, source):
    target = source.resolve_rev("HEAD")
    repo = _receiver(tmp_path)
    report = _acquire(repo, source, target, mode="subset", depth=1, blobless=True)
    assert report["chunks_transferred"] == 0
    assert report["lazy_chunks_deferred"] > 0
    assert len(repo.log(TRACKING)) == 1
    with pytest.raises(RuntimeError, match="complete history"):
        repo._native._start_acquisition(_spec(repo, target, mode="unshallow", blobless=True))
    _acquire(repo, source, target, mode="unshallow")
    assert len(repo.log(TRACKING)) == 2
    assert repo.collect_sync_inventory(target) == source.collect_sync_inventory(target)


def test_linked_worktree_keeps_unrelated_promises_and_dirty_files(tmp_path, source):
    repo = _receiver(tmp_path)
    target = source.resolve_rev("HEAD")
    _acquire(repo, source, target, mode="subset", depth=1, blobless=True)
    promises = repo.root / ".talos/promises-v1.json"
    before = json.loads(promises.read_bytes())
    assert before["parents"] and before["chunks"]
    (repo.root / "local").write_text("local")
    repo.add(["local"])
    local = repo.commit("independent history")
    path = tmp_path / "linked"
    repo.worktree_add(path, local, detached=True)
    linked = TalosRepository.open(path)
    (path / "local").write_text("uncommitted edits")
    unrelated = _receiver(tmp_path, "unrelated")
    (unrelated.root / "data").write_text("other content")
    unrelated.add(["data"])
    other = unrelated.commit("other history")
    spec = json.loads(_spec(linked, other, mode="subset", depth=1))
    spec.update(remote="other", expected=None)
    handle = linked._native._start_acquisition(json.dumps(spec))
    _supply(linked._native, handle, unrelated)
    linked._native._finish_acquisition(handle)
    after = json.loads(promises.read_bytes())
    for key in ("parents", "chunks", "filtered"):
        assert after[key] == before[key]
    assert repo.get_ref(TRACKING) == target
    assert repo.get_ref("refs/remotes/other/main") == other
    assert (path / "local").read_text() == "uncommitted edits"
    assert (repo.root / "local").read_text() == "local"


def test_reconfigured_remote_cannot_publish_a_stale_transfer(tmp_path, source):
    repo = _receiver(tmp_path)
    repo.remote_add("origin", "https://talos.test/first")
    native = repo._native
    handle = native._start_acquisition(_spec(repo, source.resolve_rev("HEAD")))
    _supply(native, handle, source)
    TalosRepository.open(repo.root).remote_add("origin", "https://talos.test/other")
    with pytest.raises(RuntimeError, match="remote changed"):
        native._finish_acquisition(handle)
    assert repo.get_ref(TRACKING) is None
    assert native._cancel_acquisition(handle) is False


def test_handles_are_single_use_and_bound_to_one_instance(tmp_path, source):
    target = source.resolve_rev("HEAD")
    repo = _receiver(tmp_path)
    native = repo._native
    handle = native._start_acquisition(_spec(repo, target))
    twin = TalosRepository.open(repo.root)._native
    with pytest.raises(RuntimeError, match="another repository instance"):
        twin._next_requests(handle)
    with pytest.raises(RuntimeError, match="another repository instance"):
        twin._cancel_acquisition(handle)
    _supply(native, handle, source)
    assert json.loads(native._finish_acquisition(handle))["snapshot_id"] == target
    with pytest.raises(RuntimeError, match="closed"):
        native._finish_acquisition(handle)
    assert native._cancel_acquisition(handle) is False

    cancelled = native._start_acquisition(_spec(repo, target))
    native._next_requests(cancelled)
    assert native._cancel_acquisition(cancelled) is True
    with pytest.raises(RuntimeError, match="closed"):
        native._next_requests(cancelled)


def test_page_types_are_checked_before_the_transfer_changes(tmp_path, source):
    target = source.resolve_rev("HEAD")
    repo = _receiver(tmp_path)
    native = repo._native
    handle = native._start_acquisition(_spec(repo, target))
    operation, keys = native._next_requests(handle)
    assert (operation, keys) == ("read", [("object", target)])
    raw = source.export_raw_blob("object", target)
    for records, error in [
        ([("object", target, bytearray(raw))], TypeError),
        ([["object", target, raw]], TypeError),
        ([("object", target)], ValueError),
        ([("objects", target, raw)], RuntimeError),
        ([("object", target.upper() + "0", raw)], RuntimeError),
        ([("object", target, raw)] * 513, RuntimeError),
    ]:
        with pytest.raises(error):
            native._accept_page(handle, records)
    with pytest.raises(TypeError):
        native._accept_probe(handle, [1])
    assert native._next_requests(handle) == (operation, keys)
    native._accept_page(handle, [("object", target, raw)])
    _supply(native, handle, source)
    native._finish_acquisition(handle)
    assert repo.get_ref(TRACKING) == target


def test_a_rejected_payload_closes_the_handle_without_publication(tmp_path, source):
    target = source.resolve_rev("HEAD")
    repo = _receiver(tmp_path)
    native = repo._native
    handle = native._start_acquisition(_spec(repo, target))
    native._next_requests(handle)
    with pytest.raises(RuntimeError, match="corrupted"):
        native._accept_page(handle, [("object", target, b"{}")])
    with pytest.raises(RuntimeError, match="closed"):
        native._next_requests(handle)
    assert repo.get_ref(TRACKING) is None
    early = native._start_acquisition(_spec(repo, target))
    with pytest.raises(RuntimeError, match="outstanding"):
        native._finish_acquisition(early)


def test_eager_uses_take_precedence_over_shared_lazy_content(tmp_path, source):
    mesh = (source.root / "mesh.bin").read_bytes()
    (source.root / "shared.bin").write_bytes(mesh)
    source.add(["shared.bin"], lazy=True)
    target = source.commit("shared")
    repo = _receiver(tmp_path)
    report = _acquire(repo, source, target, mode="full", lazy=True)
    assert report["lazy_chunks_deferred"] > 0
    assert repo.read_snapshot_file(TRACKING, "shared.bin") == mesh
    with pytest.raises(RuntimeError, match="chunk not found"):
        repo.read_snapshot_file(TRACKING, "field.bin")
    assert not (repo.root / ".talos/promises-v1.json").exists()


def test_filtered_acquisition_promises_each_deferred_chunk(tmp_path, source):
    target = source.resolve_rev("HEAD")
    repo = _receiver(tmp_path)
    report = _acquire(repo, source, target, mode="subset", blobless=True)
    promises = json.loads((repo.root / ".talos/promises-v1.json").read_bytes())
    assert promises["chunks"] == sorted(source.collect_sync_inventory(target)["chunks"])
    assert len(promises["chunks"]) == report["lazy_chunks_deferred"]
    assert promises["filtered"] == [TRACKING]
    assert promises["depth"] == {}


def test_limits_stop_the_transfer_and_cannot_be_raised(tmp_path, source):
    target = source.resolve_rev("HEAD")
    repo = _receiver(tmp_path)
    native = repo._native
    spec = json.loads(_spec(repo, target))
    for limits, error in [
        ({"max_tracked_keys": 2}, "metadata limit"),
        ({"max_layout_bytes": 1}, "pending layouts exceed"),
    ]:
        handle = native._start_acquisition(json.dumps({**spec, "limits": limits}))
        with pytest.raises(RuntimeError, match=error):
            _supply(native, handle, source)
        assert repo.get_ref(TRACKING) is None
    for limits in (
        {"max_records": 513},
        {"max_probe_keys": 0},
        {"max_tracked_keys": 4_000_001},
        {"max_layout_bytes": (2 << 30) + 1},
        {"max_page_bytes": (64 << 20) + 1},
        {"unknown": 1},
    ):
        with pytest.raises(RuntimeError):
            native._start_acquisition(json.dumps({**spec, "limits": limits}))


def test_one_record_cannot_exceed_the_native_byte_ceiling(tmp_path, source):
    target = source.resolve_rev("HEAD")
    repo = _receiver(tmp_path)
    spec = json.loads(_spec(repo, target))
    spec["limits"] = {"max_page_bytes": 4}
    handle = repo._native._start_acquisition(json.dumps(spec))
    with pytest.raises(RuntimeError, match="byte limit"):
        _supply(repo._native, handle, source, page=1)
    assert not repo.has_raw_blob("object", target)
    assert repo.get_ref(TRACKING) is None


def test_wrong_targets_keys_and_expectations_are_refused(tmp_path, source):
    target = source.resolve_rev("HEAD")
    repo = _receiver(tmp_path)
    native = repo._native
    spec = json.loads(_spec(repo, target))
    with pytest.raises(RuntimeError, match="changed during fetch"):
        native._start_acquisition(json.dumps({**spec, "expected": target}))

    tree = json.loads(source.export_raw_blob("object", target))["tree_id"]
    handle = native._start_acquisition(json.dumps({**spec, "target": tree}))
    with pytest.raises(RuntimeError, match="expected snapshot object"):
        _supply(native, handle, source)

    handle = native._start_acquisition(json.dumps(spec))
    native._next_requests(handle)
    with pytest.raises(RuntimeError, match="unexpected object"):
        native._accept_page(handle, [("object", tree, source.export_raw_blob("object", tree))])
    assert not repo.has_raw_blob("object", target)

    handle = native._start_acquisition(json.dumps(spec))
    native._next_requests(handle)
    with pytest.raises(RuntimeError, match="probe answers"):
        native._accept_probe(handle, [True])
    assert repo.get_ref(TRACKING) is None


def test_deepen_overflow_leaves_the_repository_unchanged(tmp_path, source):
    target = source.resolve_rev("HEAD")
    repo = _receiver(tmp_path)
    _acquire(repo, source, target, mode="subset", depth=1)
    promises = repo.root / ".talos/promises-v1.json"
    before = promises.read_bytes()
    with pytest.raises(RuntimeError, match="depth overflow"):
        repo._native._start_acquisition(_spec(repo, target, mode="deepen", depth=2**64 - 1))
    assert promises.read_bytes() == before
    assert repo.get_ref(TRACKING) == target


def test_an_incomplete_pinned_transfer_blocks_collection(tmp_path, source):
    target = source.resolve_rev("HEAD")
    repo = _receiver(tmp_path)
    native = repo._native
    handle = native._start_acquisition(_spec(repo, target))
    repo.pin_gc("transfer", "snapshot", target)
    with pytest.raises(RuntimeError, match="object not found"):
        repo.gc(prune_now=True, confirmed=True)
    _supply(native, handle, source)
    with pytest.raises(RuntimeError, match="layout not found"):
        repo.gc(prune_now=True, confirmed=True)
    native._finish_acquisition(handle)
    repo.unpin_gc("transfer")
    repo.gc(prune_now=True, confirmed=True)
    assert repo.read_snapshot_file(TRACKING, "note.txt") == b"second\n"
    assert repo.collect_sync_inventory(target) == source.collect_sync_inventory(target)


@pytest.mark.parametrize(
    "selection",
    [
        {"mode": "subset", "depth": 0},
        {"mode": "subset", "depth": True},
        {"mode": "subset", "depth": -1},
        {"mode": "deepen", "depth": 1},
        {"mode": "unshallow"},
        {"mode": "full", "depth": 1},
        {"mode": "proven"},
    ],
)
def test_invalid_selections_are_refused(tmp_path, source, selection):
    repo = _receiver(tmp_path)
    with pytest.raises(RuntimeError):
        repo._native._start_acquisition(_spec(repo, source.resolve_rev("HEAD"), **selection))
    assert repo.get_ref(TRACKING) is None
