import json
import ssl
from contextlib import contextmanager
from functools import partial
from types import SimpleNamespace

import httpx
import pytest
from talos_ci import TalosRepository
from talos_ci._native import NativeRepo
from talos_ci.remote import hydrate
from talos_ci.remote.http import RemoteHttpError
from talos_ci.remote.negotiation import PROBE, PROTOCOL_LIMITS, READ, SUBSET
from talos_ci.remote.subset import clone_subset_http, deepen_http
from talos_ci.remote.transfer import layout_chunk_hashes
from test_batch_fetch import BASE, METADATA, PROBES, READS, TRACKING, _commit, _serving

ALL = (PROBE, READ, SUBSET)
OLD_MODEL = b"A" * 5000
MODEL = b"B" * 5000
SIDE = b"side\n"


def _build(server):
    base = _commit(server, {"model.bin": OLD_MODEL}, "base")
    server.branch_create("side")
    server.checkout("side")
    side = _commit(server, {"side.txt": SIDE}, "side")
    server.checkout("main")
    second = _commit(server, {"model.bin": MODEL}, "second")
    server.merge("side")
    tip = server.resolve_rev("main")
    assert set(server.get_snapshot(tip)["snapshot"]["parents"]) == {side, second}
    server.branch_create("feature/extra")
    server.checkout("feature/extra")
    extra = _commit(server, {"extra.bin": b"X" * 5000}, "extra")
    server.checkout("main")
    return SimpleNamespace(base=base, side=side, second=second, tip=tip, extra=extra)


@contextmanager
def _hosting(tmp_path, monkeypatch, capabilities=ALL):
    with _serving(tmp_path, monkeypatch, capabilities) as served:
        context = ssl.create_default_context(cafile=tmp_path / "cert.pem")
        trusted = partial(httpx.Client, verify=context, trust_env=False)
        monkeypatch.setattr(httpx, "Client", trusted)
        served.ids = _build(served.server)
        yield served


@pytest.fixture
def remote(tmp_path, monkeypatch):
    with _hosting(tmp_path, monkeypatch) as served:
        yield served


@pytest.fixture
def cas(remote, tmp_path):
    path = tmp_path / "cas"
    remote.server.remote_add("cas", str(path))
    for branch in ("main", "feature/extra"):
        remote.server.push_local_remote("cas", branch=branch)
    return path


def _clone(remote, dest, branch="main", depth=1, blobless=True):
    report = clone_subset_http(remote.url, dest, branch, depth, blobless, client=remote.client)
    return TalosRepository.open(dest), report


def _native_clone(cas, dest, depth, blobless):
    report = json.loads(NativeRepo.clone_subset_json(str(cas), str(dest), "main", depth, blobless))
    return TalosRepository.open(dest), report


def _promises(repo):
    return json.loads((repo.root / ".talos/promises-v1.json").read_bytes())


def _history(repo, rev=TRACKING):
    return [row["id"] for row in repo.log(rev)]


def _files(repo):
    return {
        str(path.relative_to(repo.root)): path.read_bytes()
        for path in repo.root.rglob("*")
        if path.is_file() and ".talos" not in path.relative_to(repo.root).parts
    }


def _chunks(repo, path, rev="HEAD"):
    entry = next(row for row in repo.snapshot_tree(rev)["entries"] if row["path"] == path)
    artifact = json.loads(repo.export_raw_blob("object", entry["artifact_id"]))
    layout = json.loads(repo.export_raw_blob("layout", artifact["content_hash"]))
    return set(layout_chunk_hashes(layout))


def _chunk_file(repo, chunk):
    return next((repo.root / ".talos/store/chunks").rglob(f"{chunk}.chk"))


def _state(repo, remote):
    keys = {
        (kind, key)
        for tip in (remote.ids.tip, remote.ids.extra)
        for kind in ("object", "layout", "chunk")
        for key in remote.server.collect_sync_inventory(tip)[kind + "s"]
    }
    return {
        "content": {key for key in keys if repo.has_raw_blob(*key)},
        "promises": _promises(repo),
        "tracking": repo.remote_tracking_refs("origin"),
        "history": _history(repo),
        "branches": {(row["name"], row["target"]) for row in repo.branches()},
        "current": repo.current_branch(),
        "upstream": repo.branch_upstream("main"),
        "files": _files(repo),
    }


@pytest.mark.parametrize(
    ("depth", "blobless", "generations"),
    [(1, False, 1), (1, True, 1), (2, True, 3), (None, True, 4)],
)
def test_subset_clone_matches_the_native_selection(
    remote, cas, tmp_path, depth, blobless, generations
):
    hosted, report = _clone(remote, tmp_path / "hosted", depth=depth, blobless=blobless)
    assert remote.calls.count(METADATA) == 1
    assert set(remote.calls) <= {METADATA, PROBES, READS}
    native, expected = _native_clone(cas, tmp_path / "native", depth, blobless)
    assert report == expected
    assert _state(hosted, remote) == _state(native, remote)
    assert len(_history(hosted)) == generations
    assert hosted.remote_tracking_refs("origin") == {"main": remote.ids.tip}
    assert not hosted.has_raw_blob("object", remote.ids.extra)
    assert _files(hosted) == ({} if blobless else {"model.bin": MODEL, "side.txt": SIDE})
    assert (report["chunks_transferred"] == 0) is blobless


def test_cli_clones_hydrates_deepens_and_completes_after_the_tip_moves(remote, cli, tmp_path):
    server, ids = remote.server, remote.ids
    server.branch_rename("main", "trunk")
    root = tmp_path / "clone"
    options = ("--depth", 1, "--filter", "blob:none", "--json")
    report = json.loads(cli(tmp_path, "clone", remote.url, root, *options))
    assert (report["branch"], report["snapshot_id"]) == ("trunk", ids.tip)
    assert report["direction"] == "fetch"
    repo = TalosRepository.open(root)
    assert _files(repo) == {}
    check = json.loads(cli(root, "fsck", "--json"))
    assert not check["errors"] and check["deferred"]

    cli(root, "hydrate", "model.bin")
    assert _files(repo) == {"model.bin": MODEL}
    moved = _commit(server, {"model.bin": b"C" * 5000}, "moved")
    for option, expected in (
        (("--deepen", 1), {ids.tip, ids.second, ids.side}),
        (("--unshallow",), {ids.tip, ids.second, ids.side, ids.base}),
    ):
        result = json.loads(cli(root, "fetch", *option, "--json"))
        assert [row["snapshot_id"] for row in result["reports"]] == [ids.tip]
        assert {row["id"] for row in json.loads(cli(root, "log", "--json"))} == expected
        assert repo.remote_tracking_refs("origin") == {"trunk": ids.tip}
        assert _files(repo) == {"model.bin": MODEL}
    assert repo.collect_sync_inventory(ids.tip) == server.collect_sync_inventory(ids.tip)
    assert repo.read_snapshot_file(ids.base, "model.bin") == OLD_MODEL
    assert not repo.has_raw_blob("object", moved)
    assert not repo.has_raw_blob("object", ids.extra)
    assert not json.loads(cli(root, "fsck", "--json"))["errors"]


@pytest.mark.parametrize(
    ("mode", "capabilities"),
    [("batch", (PROBE, READ)), ("auto", (PROBE, READ)), ("auto", ()), ("legacy", ALL)],
)
def test_unsupported_subset_stops_before_the_destination(
    tmp_path, monkeypatch, refuse_clone, mode, capabilities
):
    with _hosting(tmp_path, monkeypatch, capabilities) as remote:
        monkeypatch.setenv("TALOS_TRANSFER_MODE", mode)
        refuse_clone(remote)
        assert set(remote.calls) <= {METADATA}


@pytest.fixture
def refuse_clone(tmp_path):
    def attempt(remote, **options):
        dest = tmp_path / "refused"
        with pytest.raises((RuntimeError, ValueError)):
            _clone(remote, dest, **options)
        assert not dest.exists()

    return attempt


@pytest.mark.parametrize("options", [{"depth": 0}, {"depth": True}, {"branch": "absent"}])
def test_invalid_selection_creates_no_clone(remote, refuse_clone, options):
    refuse_clone(remote, **options)
    assert READS not in remote.calls
    assert not remote.calls or "branch" in options


def test_interrupted_and_occupied_clones_publish_nothing(remote, refuse_clone, tmp_path):
    def deny_second_page(path):
        return "denied" if path == READS[1] and remote.calls.count(READS) > 1 else None

    remote.before = deny_second_page
    refuse_clone(remote)
    assert remote.calls.count(READS) == 2
    remote.before = None
    occupied = tmp_path / "occupied"
    occupied.mkdir()
    (occupied / "keep").write_text("mine")
    with pytest.raises((RuntimeError, ValueError)):
        _clone(remote, occupied)
    assert [path.name for path in occupied.iterdir()] == ["keep"]
    assert (occupied / "keep").read_text() == "mine"


def test_clone_keeps_its_observed_tip_when_the_branch_moves(remote, tmp_path):
    moved = []

    def advance(path):
        if path == READS[1] and not moved:
            moved.append(_commit(remote.server, {"model.bin": b"C" * 5000}, "moved"))

    remote.before = advance
    repo, report = _clone(remote, tmp_path / "clone", blobless=False)
    assert moved and report["snapshot_id"] == remote.ids.tip
    assert repo.remote_tracking_refs("origin") == {"main": remote.ids.tip}
    assert _files(repo)["model.bin"] == MODEL
    assert not repo.has_raw_blob("object", moved[0])


def test_deepen_extends_an_existing_filtered_clone(remote, cas, tmp_path):
    hosted, _ = _native_clone(cas, tmp_path / "hosted", 1, True)
    native, _ = _native_clone(cas, tmp_path / "native", 1, True)
    hosted.remote_add("origin", remote.url)
    (hosted.root / "side.txt").write_bytes(b"my edit\n")
    (hosted.root / "notes.txt").write_bytes(b"untracked\n")
    before = hosted.status()
    for depth in (1, None):
        remote.calls.clear()
        report = deepen_http(hosted, "origin", "main", depth, client=remote.client)
        expected = json.loads(
            native._native.fetch_subset_json("origin", "main", depth, False, True)
        )
        assert report == expected
        left, right = _state(hosted, remote), _state(native, remote)
        assert left.pop("files") == {"side.txt": b"my edit\n", "notes.txt": b"untracked\n"}
        right.pop("files")
        assert left == right
        assert hosted.status() == before
        assert remote.calls.count(METADATA) == 1
        assert set(remote.calls) <= {METADATA, PROBES, READS}
    assert set(_history(hosted)) == {
        remote.ids.tip,
        remote.ids.second,
        remote.ids.side,
        remote.ids.base,
    }


def test_deepen_refuses_invalid_requests_without_the_network(remote, tmp_path):
    repo = TalosRepository.init(tmp_path / "online")
    repo.remote_add("origin", remote.url)
    offline = TalosRepository.init(tmp_path / "offline", offline=True)
    offline.remote_add("origin", remote.url)
    for target, name, depth, message in (
        (offline, "origin", 1, "refusing network remote"),
        (repo, remote.url, 1, "configured remote name"),
        (repo, "absent", 1, "Unknown remote"),
        (repo, "origin", 0, "positive"),
        (repo, "origin", None, "fetch first"),
    ):
        with pytest.raises((RuntimeError, ValueError), match=message):
            deepen_http(target, name, "main", depth, client=remote.client)
    assert not remote.calls


@pytest.mark.parametrize("change", ["tracking", "remote"])
def test_deepen_refuses_local_changes_during_discovery(remote, tmp_path, change):
    repo, _ = _clone(remote, tmp_path / "clone")
    before = _promises(repo)
    remote.calls.clear()

    def interfere(path):
        if path == BASE:
            other = TalosRepository.open(repo.root)
            if change == "tracking":
                assert other.delete_remote_ref("origin", "main", remote.ids.tip)
            else:
                other.remote_add("origin", "https://elsewhere.test/wing")

    remote.before = interfere
    with pytest.raises((RuntimeError, ValueError)):
        deepen_http(repo, "origin", "main", 1, client=remote.client)
    assert READS not in remote.calls
    assert _promises(repo) == before
    assert repo.get_ref(TRACKING) == (None if change == "tracking" else remote.ids.tip)


@pytest.mark.parametrize("mode", ["batch", "auto", "legacy"])
def test_hydration_requests_only_selected_missing_chunks(remote, tmp_path, monkeypatch, mode):
    repo, _ = _clone(remote, tmp_path / "clone")
    repo.remote_add("a-mirror", "https://127.0.0.1:1/wing")
    opened = []
    original = hydrate.open_backend

    def record(spec, client):
        opened.append(spec["url"])
        return original(spec, client)

    monkeypatch.setattr(hydrate, "open_backend", record)
    monkeypatch.setenv("TALOS_TRANSFER_MODE", mode)
    model, side = _chunks(repo, "model.bin"), _chunks(repo, "side.txt")
    remote.calls.clear()
    assert repo.hydrate(["model.bin"]) == ["model.bin"]
    assert opened == [remote.url]
    if mode == "legacy":
        assert set(remote.calls) == {("GET", f"{BASE}/chunks/{chunk}") for chunk in model}
    else:
        assert remote.calls == [METADATA, PROBES, READS]
    assert _files(repo) == {"model.bin": MODEL}
    assert not any(repo.has_raw_blob("chunk", chunk) for chunk in side - model)

    remote.calls.clear()
    assert repo.hydrate(["model.bin"]) == ["model.bin"]
    assert not remote.calls
    hydrate.fetch_hydration_chunks(repo, [str(repo.root / "side.txt")])
    assert all(repo.has_raw_blob("chunk", chunk) for chunk in side)
    assert repo.hydrate() == ["side.txt"]
    assert _files(repo) == {"model.bin": MODEL, "side.txt": SIDE}


def test_hydration_preserves_an_edited_placeholder(remote, tmp_path):
    repo, _ = _clone(remote, tmp_path / "clone")
    (repo.root / "model.bin").write_bytes(b"my edit")
    with pytest.raises(RuntimeError, match="modified"):
        repo.hydrate(["model.bin"])
    assert _files(repo) == {"model.bin": b"my edit"}


@pytest.mark.parametrize("vanishes", [False, True])
def test_hydration_keeps_available_chunks_when_another_is_missing(remote, tmp_path, vanishes):
    repo, _ = _clone(remote, tmp_path / "clone")
    (lost,) = _chunks(repo, "model.bin")
    stored = _chunk_file(remote.server, lost)

    def vanish(path):
        if path == READS[1]:
            stored.unlink(missing_ok=True)

    if vanishes:
        remote.before = vanish
    else:
        stored.unlink()
    remote.calls.clear()
    with pytest.raises(RuntimeError, match="chunk not found"):
        repo.hydrate(["model.bin", "side.txt"])
    assert remote.calls.count(READS) == (2 if vanishes else 1)
    assert not repo.has_raw_blob("chunk", lost)
    assert all(repo.has_raw_blob("chunk", chunk) for chunk in _chunks(repo, "side.txt"))
    assert _files(repo) == {}


@pytest.mark.parametrize(("failure", "status"), [("denied", 403), ("corrupt", 500)])
def test_hydration_stops_without_trying_another_remote(
    remote, tmp_path, monkeypatch, failure, status
):
    repo, _ = _clone(remote, tmp_path / "clone")
    repo.remote_add("second", "https://127.0.0.1:1/wing")
    (chunk,) = _chunks(repo, "model.bin")
    if failure == "denied":
        remote.before = lambda path: "denied" if path == READS[1] else None
    else:
        stored = _chunk_file(remote.server, chunk)
        size = stored.stat().st_size
        stored.unlink()
        stored.write_bytes(b"\0" * size)
    opened = []
    original = hydrate.open_backend

    def record(spec, client):
        opened.append(spec["url"])
        return original(spec, client)

    monkeypatch.setattr(hydrate, "open_backend", record)
    with pytest.raises(RemoteHttpError) as caught:
        repo.hydrate(["model.bin"])
    assert caught.value.status_code == status
    assert opened == [remote.url]
    assert not repo.has_raw_blob("chunk", chunk)
    assert _files(repo) == {}


def test_hydration_rejects_a_corrupt_reply(remote, tmp_path, monkeypatch):
    repo, _ = _clone(remote, tmp_path / "clone")
    (chunk,) = _chunks(repo, "model.bin")

    def corrupt_pages(keys):
        records = [SimpleNamespace(key=key, payload=b"not a chunk") for key in keys]
        yield SimpleNamespace(records=records)

    batch = SimpleNamespace(
        limits=PROTOCOL_LIMITS, probe=lambda keys: [True] * len(keys), read_pages=corrupt_pages
    )
    monkeypatch.setattr("talos_ci.remote.hosted.select_batch", lambda *_, **__: batch)
    with pytest.raises(hydrate.InvalidRemoteChunk):
        repo.hydrate(["model.bin"])
    assert not repo.has_raw_blob("chunk", chunk)
    assert _files(repo) == {}


def test_implicit_hydration_skips_sparse_exclusions(remote, tmp_path):
    repo, _ = _clone(remote, tmp_path / "clone")
    repo.set_sparse_patterns(["model.bin"])
    assert repo.status()["sparse_excluded"] == ["side.txt"]
    assert repo.hydrate() == ["model.bin"]
    assert _files(repo) == {"model.bin": MODEL}
    assert not any(repo.has_raw_blob("chunk", chunk) for chunk in _chunks(repo, "side.txt"))
    remote.calls.clear()
    assert repo.hydrate() == []
    assert not remote.calls


def test_exact_hydration_does_not_follow_a_replaced_leaf(remote, tmp_path):
    repo, _ = _clone(remote, tmp_path / "clone")
    path = repo.root / "model.bin"
    path.symlink_to("side.txt")
    with pytest.raises(RuntimeError, match="modified"):
        repo.hydrate([str(path)])
    assert path.is_symlink()
    assert not any(repo.has_raw_blob("chunk", chunk) for chunk in _chunks(repo, "side.txt"))
    path.unlink()
    remote.calls.clear()
    assert repo.hydrate(["subdir/../model.bin"]) == ["model.bin"]
    assert not remote.calls
    assert path.read_bytes() == MODEL


def test_hydration_falls_back_after_unavailable_mirror(remote, tmp_path, monkeypatch):
    repo, _ = _clone(remote, tmp_path / "clone")
    repo.remote_add("mirror", remote.url)
    repo.remote_add("origin", "https://mirror.test/wing")
    opened = []
    original = hydrate.open_backend

    def first_unavailable(spec, client):
        opened.append(spec["url"])
        if len(opened) == 1:
            raise OSError("unreachable")
        return original(spec, client)

    monkeypatch.setattr(hydrate, "open_backend", first_unavailable)
    assert repo.hydrate(["side.txt"]) == ["side.txt"]
    assert opened == ["https://mirror.test/wing", remote.url]
    assert _files(repo) == {"side.txt": SIDE}


def test_existing_filtered_clone_can_complete_after_rollback_is_reversed(
    remote, tmp_path, monkeypatch
):
    from talos_ci.server import transfer_api

    repo, _ = _clone(remote, tmp_path / "clone")
    initial = _state(repo, remote)
    enabled = transfer_api.capabilities
    with monkeypatch.context() as patch:
        patch.setattr(
            transfer_api,
            "capabilities",
            lambda settings: [name for name in enabled(settings) if name != SUBSET],
        )
        patch.setenv("TALOS_TRANSFER_MODE", "auto")
        remote.calls.clear()
        with pytest.raises(RuntimeError, match="subset-v1"):
            deepen_http(repo, "origin", "main", None, client=remote.client)
        assert remote.calls == [METADATA]
        assert _state(repo, remote) == initial
        patch.setenv("TALOS_TRANSFER_MODE", "legacy")
        remote.calls.clear()
        assert repo.hydrate(["side.txt"]) == ["side.txt"]
        assert all(method == "GET" and "/chunks/" in path for method, path in remote.calls)
        assert not (repo.root / "model.bin").exists()

    reopened = TalosRepository.open(repo.root)
    report = deepen_http(reopened, "origin", "main", None, client=remote.client)
    assert report["snapshot_id"] == remote.ids.tip
    assert reopened.collect_sync_inventory("HEAD") == remote.server.collect_sync_inventory("main")
    assert reopened.hydrate() == ["model.bin"]
    assert _files(reopened) == {"side.txt": SIDE, "model.bin": MODEL}


@pytest.mark.parametrize("source", ["s3://bucket/key", "unsupported://host/key"])
def test_subset_cli_refuses_unsupported_transports_before_initialization(cli, tmp_path, source):
    dest = tmp_path / "unused" / "clone"
    cli(tmp_path, "clone", source, dest, "--depth", 1, error="selected history requires")
    assert not dest.parent.exists()
    repo = TalosRepository.init(tmp_path / "local")
    cli(repo.root, "fetch", source, "main", "--deepen", 1, error="configured remote name")
