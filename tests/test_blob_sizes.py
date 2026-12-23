import json
from collections import Counter
from contextlib import nullcontext
from types import SimpleNamespace

import pytest
from talos_ci import TalosRepository
from talos_ci.references import References
from talos_ci.remote import sync
from talos_ci.remote.http import RemoteHttpError
from talos_ci.remote.protocol import RefObservation, blob_key
from talos_ci.remote.transfer import download_revision, transfer_report, upload_inventory


def _hash(value):
    return f"{value:064x}"


def test_binding_checks_shape_and_preserves_order(tmp_path):
    repo = TalosRepository.init(tmp_path / "repo")
    (repo.root / "a.txt").write_text("content\n")
    repo.add(["a.txt"])
    tip = repo.commit("test")
    inventory = repo.collect_sync_inventory(tip)
    for kind in ("chunk", "layout", "object"):
        hashes = [*reversed(inventory[kind + "s"]), _hash(0)]
        assert repo._stored_lengths(kind, hashes) == [
            len(repo.export_raw_blob(kind, key)) for key in hashes[:-1]
        ] + [None]

    keys = [_hash(value) for value in range(1025)]
    assert repo._stored_lengths("object", keys[:1024]) == [None] * 1024
    for kind, hashes, error in [
        ("object", keys, "1024"),
        ("object", [tip, tip], "duplicate"),
        ("object", ["A" * 64], "invalid hex hash"),
        ("object", ["/" * 64], "invalid hex hash"),
        ("object", ["1"], "invalid hex hash"),
        ("missing", [], "unknown blob kind"),
    ]:
        with pytest.raises(RuntimeError, match=error):
            repo._stored_lengths(kind, hashes)


class _Repository:
    def __init__(self, blobs):
        self.blobs = dict(blobs)
        self.exports = Counter()
        self.probes = Counter()
        self.confirmed = {}
        self.indexed = []

    def has_raw_blob(self, kind, key):
        self.probes[kind, key] += 1
        return (kind, key) in self.blobs

    def export_raw_blob(self, kind, key):
        self.exports[kind, key] += 1
        return self.blobs[kind, key]

    def import_raw_blob(self, kind, key, raw):
        self.blobs[kind, key] = raw

    def _confirm_raw_blobs(self, kind, keys):
        self.confirmed[kind] = set(keys)

    def index_imported_snapshot(self, key):
        self.indexed.append(key)


class _MixedWheelRepository(_Repository, References):
    _native = SimpleNamespace()


class _MeasuredRepository(_Repository):
    def __init__(self, blobs):
        super().__init__(blobs)
        self.calls = []

    def _stored_lengths(self, kind, keys):
        assert 0 < len(keys) <= 1024
        assert len(set(keys)) == len(keys)
        self.calls.append((kind, keys))
        return [len(self.blobs[kind, key]) if (kind, key) in self.blobs else None for key in keys]


class _Remote:
    def __init__(self, blobs):
        self.blobs = {blob_key(kind, key): raw for (kind, key), raw in blobs.items()}
        self.gets = []
        self.puts = []

    def exists(self, key):
        return key in self.blobs

    def get(self, key):
        self.gets.append(key)
        return self.blobs[key]

    def put(self, key, raw):
        self.puts.append(key)
        self.blobs[key] = raw


class _ChunkProbeRemote(_Remote):
    def missing(self, keys):
        assert all(key.startswith("chunks/") for key in keys)
        return {key for key in keys if not self.exists(key)}


def _layout(content, chunks):
    return json.dumps(
        {
            "encoding": "raw-cdc",
            "content_hash": content,
            "size_bytes": len(chunks),
            "chunks": [{"hash": key} for key in chunks],
        }
    ).encode()


@pytest.mark.parametrize("remote_type", [_Remote, _ChunkProbeRemote])
def test_upload_batches_preserve_duplicate_and_missing_lazy_counts(remote_type):
    chunks = [_hash(value) for value in range(1025)]
    objects = [_hash(value) for value in range(2000, 3025)]
    a, b = _hash(8000), _hash(8001)
    layouts = {("layout", a): _layout(a, [chunks[0]]), ("layout", b): _layout(b, chunks)}
    here = {
        **layouts,
        **{("chunk", key): b"frame" for key in chunks[:-1]},
        **{("object", key): b"object" for key in objects},
    }
    there = {**here, ("chunk", chunks[-1]): b"remote-only"}
    del there["layout", a]
    inventory = {"layouts": [a, b], "objects": objects}
    reports = []
    for repo_type in (_MeasuredRepository, _MixedWheelRepository, _Repository):
        repo = repo_type(here)
        remote = remote_type(there)
        report = transfer_report("push", "origin", "main", objects[0])
        upload_inventory(repo, remote, inventory, report)
        assert remote.gets == [blob_key("layout", b)]
        assert remote.puts == [blob_key("layout", a)]
        assert report["chunks_skipped"] == 1026
        assert report["bytes_deduplicated"] == 1025 * (len(b"frame") + len(b"object")) + len(
            layouts["layout", b]
        )
        if isinstance(repo, _MeasuredRepository):
            assert {kind for kind, _ in repo.exports} == {"layout"}
            assert not repo.probes
            assert [(kind, len(keys)) for kind, keys in repo.calls] == [
                ("chunk", 1024),
                ("chunk", 1),
                ("object", 1024),
                ("object", 1),
            ]
        else:
            assert repo.exports["chunk", chunks[0]] == 2
            assert repo.exports["chunk", chunks[-1]] == 0
            assert repo.exports["object", objects[-1]] == 1
        reports.append(report)
    assert reports[0] == reports[1] == reports[2]


def _download_graph():
    chunks = [_hash(value) for value in range(1026)]
    tip, tree, artifact, content = map(_hash, range(2000, 2004))
    entry = {"artifact_id": artifact, "hydration": "lazy"}
    objects = {
        ("object", tip): {"parents": [], "tree_id": tree, "derivations": []},
        ("object", tree): {"entries": [entry, entry]},
        ("object", artifact): {"content_hash": content},
    }
    blobs = {
        **{key: json.dumps(raw).encode() for key, raw in objects.items()},
        ("layout", content): _layout(content, [*chunks[:1023], chunks[0], *chunks[1023:]]),
        **{("chunk", key): b"payload" for key in chunks[:-1]},
    }
    return tip, chunks, blobs


def test_download_batches_preserve_graph_reads_confirmations_and_counters():
    tip, chunks, blobs = _download_graph()
    reports = []
    for repo_type in (_MeasuredRepository, _MixedWheelRepository, _Repository):
        repo = repo_type(blobs)
        remote = _Remote({})
        report = transfer_report("fetch", "origin", "main", tip)
        download_revision(repo, remote, tip, True, report)
        assert not remote.gets
        assert report["chunks_skipped"] == 1025
        assert report["lazy_chunks_deferred"] == 1
        assert report["objects_skipped"] == 4
        assert repo.indexed == [tip]
        assert repo.confirmed == {
            kind: {key for blob_kind, key in blobs if blob_kind == kind}
            for kind in ("chunk", "layout", "object")
        }
        if isinstance(repo, _MeasuredRepository):
            assert {kind for kind, _ in repo.exports} == {"object", "layout"}
            assert all(kind != "chunk" for kind, _ in repo.probes)
            assert repo.calls == [("chunk", chunks[:1024]), ("chunk", chunks[1024:])]
        else:
            assert (
                sum(count for (kind, _), count in repo.exports.items() if kind == "chunk") == 1025
            )
        reports.append(report)
    assert reports[0] == reports[1] == reports[2]


def test_native_lookup_errors_are_not_treated_as_missing_or_an_old_binding():
    tip, _, blobs = _download_graph()

    class Unreadable(_Repository):
        def _stored_lengths(self, *_):
            raise PermissionError("unreadable")

    repo = Unreadable(blobs)
    with pytest.raises(PermissionError, match="unreadable"):
        download_revision(
            repo, _Remote({}), tip, True, transfer_report("fetch", "origin", "main", tip)
        )
    assert not repo.indexed
    assert {kind for kind, _ in repo.exports} == {"object", "layout"}


def test_accounting_failure_cannot_publish_a_leased_push(tmp_path, monkeypatch):
    repo = TalosRepository.init(tmp_path / "repo")
    (repo.root / "a.txt").write_text("content\n")
    repo.add(["a.txt"])
    repo.commit("base")
    tip = repo.branch_create("work")
    previous = _hash(1)
    inventory = repo.collect_sync_inventory("work")
    blobs = {
        (kind, key): repo.export_raw_blob(kind, key)
        for kind in ("object", "layout", "chunk")
        for key in inventory[kind + "s"]
    }
    publication = []

    class LeasedRemote(_Remote):
        def observe_ref(self, name):
            assert name == "refs/heads/work"
            return RefObservation(previous, "1")

        def preserve_displaced(self, data):
            publication.append(("preserved", json.loads(data)["previous"]))

        def publish_ref(self, name, observed, target, *, force):
            assert force and observed == RefObservation(previous, "1")
            publication.append((name, target))

    remote = LeasedRemote(blobs)
    monkeypatch.setattr(sync, "open_backend", lambda *_: nullcontext(remote))
    uri = "https://example.test/repo"

    def push():
        return sync.push_remote(repo, uri, branch="work", force_with_lease=f"work:{previous}")

    lookup = repo._stored_lengths

    def unreadable(kind, keys):
        if kind == "object":
            raise PermissionError("unreadable")
        return lookup(kind, keys)

    with monkeypatch.context() as patch:
        patch.setattr(References, "_stored_lengths", property(lambda _: unreadable))
        with pytest.raises(PermissionError, match="unreadable"):
            push()
    assert not publication
    assert repo.get_ref("refs/remotes/origin/work") is None
    assert push()["snapshot_id"] == tip
    assert publication == [("preserved", previous), ("refs/heads/work", tip)]
    assert repo.get_ref("refs/remotes/origin/work") == tip


@pytest.mark.parametrize("winner_present", [True, False])
def test_layout_race_preserves_winner_checks_and_local_length(winner_present):
    content, local, winner, tip = map(_hash, range(10, 14))
    local_raw = _layout(content, [local])
    winner_raw = _layout(content, [winner]) + b"  "
    here = {("chunk", local): b"frame", ("layout", content): local_raw, ("object", tip): b"object"}
    there = {("chunk", winner): b"other"} if winner_present else {}
    key = blob_key("layout", content)

    class RacingRemote(_Remote):
        def put(self, remote_key, raw):
            if remote_key == key:
                super().put(remote_key, winner_raw)
                raise RemoteHttpError(409, "exists")
            super().put(remote_key, raw)

    reports = []
    for repo_type in (_MeasuredRepository, _MixedWheelRepository):
        remote = RacingRemote(there)
        report = transfer_report("push", "origin", "main", tip)
        args = (repo_type(here), remote, {"layouts": [content], "objects": [tip]}, report)
        if winner_present:
            upload_inventory(*args)
            assert report["layouts_skipped"] == 1
            assert report["bytes_deduplicated"] == len(local_raw)
        else:
            with pytest.raises(RuntimeError, match="missing chunk"):
                upload_inventory(*args)
            assert blob_key("object", tip) not in remote.blobs
        assert remote.blobs[key] == winner_raw
        reports.append(report)
    assert reports[0] == reports[1]
