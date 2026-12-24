from contextlib import contextmanager
from types import SimpleNamespace

import httpx
import pytest
from starlette.responses import Response
from talos_ci import TalosRepository
from talos_ci.remote import clone_remote, fetch_remote, pull_remote
from talos_ci.remote.batch_http import open_batch
from talos_ci.remote.frames import MEDIA_TYPE
from talos_ci.remote.http import HttpRemoteBackend
from talos_ci.remote.negotiation import PROBE, READ, Limits
from talos_ci.remote.receive import receive_branch
from test_transfer_tls import hosted, serve_tls

BASE = "/v1/repos/wing"
METADATA = ("GET", BASE)
PROBES = ("POST", BASE + "/transfer/probe")
READS = ("POST", BASE + "/transfer/read")
TRACKING = "refs/remotes/origin/main"
LOCAL = "refs/heads/main"


def _commit(repo, files, message="snapshot", **options):
    for name, data in files.items():
        (repo.root / name).write_bytes(data)
    repo.add(sorted(files), **options)
    return repo.commit(message)


@contextmanager
def _serving(tmp_path, monkeypatch, capabilities=(PROBE, READ)):
    monkeypatch.setenv("TALOS_TRANSFER_MODE", "batch")
    app, token, server = hosted(tmp_path / "server", capabilities)
    remote = SimpleNamespace(server=server, token=token, calls=[], before=None)

    async def monitor(scope, receive, send):
        remote.calls.append((scope["method"], scope["path"]))
        action = remote.before(scope["path"]) if remote.before else None
        if action == "denied":
            await Response(status_code=403)(scope, receive, send)
        elif action == "truncated":
            headers = [(b"content-type", MEDIA_TYPE.encode()), (b"content-length", b"4096")]
            await send({"type": "http.response.start", "status": 200, "headers": headers})
            await send({"type": "http.response.body", "body": b"T", "more_body": True})
        else:
            await app(scope, receive, send)

    with (
        serve_tls(tmp_path, monitor) as (url, context),
        httpx.Client(verify=context, trust_env=False) as client,
    ):
        origin = url.removesuffix("/wing")
        monkeypatch.setattr("talos_ci.remote.http.credentials", lambda: {origin: token})
        remote.url, remote.client = url, client
        yield remote


@pytest.fixture
def remote(tmp_path, monkeypatch):
    with _serving(tmp_path, monkeypatch) as served:
        served.first = _commit(
            served.server, {"a.txt": b"one\n", "b.bin": bytes(range(256)) * 200}, "first"
        )
        served.tip = _commit(served.server, {"a.txt": b"two\n"}, "second")
        yield served


@pytest.fixture
def peer(remote, tmp_path):
    repo, _ = clone_remote(remote.url, tmp_path / "peer", s3_client=remote.client)
    remote.calls.clear()
    return repo


def _fetch(repo, remote, **options):
    return fetch_remote(repo, "origin", s3_client=remote.client, **options)


def _assert_one_discovery(remote):
    assert remote.calls.count(METADATA) == 1
    assert set(remote.calls) <= {METADATA, PROBES, READS}


def _state(repo, server):
    refs = repo.remote_tracking_refs("origin")
    keys = {
        (kind, key)
        for tip in refs.values()
        for kind in ("object", "layout", "chunk")
        for key in server.collect_sync_inventory(tip)[kind + "s"]
    }
    return {
        "tracking": refs,
        "current": repo.current_branch(),
        "branches": {(item["name"], item["target"]) for item in repo.branches()},
        "content": {key for key in keys if repo.has_raw_blob(*key)},
        "files": {
            str(path.relative_to(repo.root)): path.read_bytes()
            for path in repo.root.rglob("*")
            if path.is_file() and ".talos" not in path.relative_to(repo.root).parts
        },
    }


@pytest.mark.parametrize("lazy", [False, True])
def test_default_clone_matches_the_legacy_clone(remote, tmp_path, monkeypatch, lazy):
    server = remote.server
    server.branch_create("feature/flap")
    server.checkout("feature/flap")
    flap = _commit(server, {"flap.txt": b"twenty\n"}, "flap")
    server.checkout("main")
    server.branch_rename("main", "trunk")
    trunk = _commit(server, {"mesh.txt": b"heavy contents"}, "mesh", lazy=True)

    batch, report = clone_remote(remote.url, tmp_path / "batch", lazy=lazy, s3_client=remote.client)
    _assert_one_discovery(remote)
    assert READS in remote.calls

    remote.calls.clear()
    monkeypatch.setenv("TALOS_TRANSFER_MODE", "legacy")
    legacy, expected = clone_remote(
        remote.url, tmp_path / "legacy", lazy=lazy, s3_client=remote.client
    )
    assert not {PROBES, READS} & set(remote.calls)
    assert report == expected
    assert _state(batch, server) == _state(legacy, server)
    assert batch.remote_tracking_refs("origin") == {"trunk": trunk, "feature/flap": flap}
    assert batch.current_branch() == "trunk"
    assert (batch.root / "mesh.txt").exists() is not lazy
    assert batch.audit_verify()["valid"]


@pytest.mark.parametrize("branch", [None, "main"])
def test_unchanged_fetch_repairs_missing_chunks_only(remote, peer, branch):
    (report,) = _fetch(peer, remote, branch=branch)["reports"]
    _assert_one_discovery(remote)
    assert READS not in remote.calls
    assert report["bytes_transferred"] == 0
    assert report["snapshot_id"] == remote.tip

    files = {path: path.read_bytes() for path in (peer.root / ".talos/store/chunks").rglob("*.chk")}
    for path in files:
        path.unlink()
    remote.calls.clear()
    (report,) = _fetch(peer, remote, branch=branch)["reports"]
    _assert_one_discovery(remote)
    assert {PROBES, READS} <= set(remote.calls)
    assert report["chunks_transferred"] == len(files) > 0
    assert {path: path.read_bytes() for path in files} == files


def test_pull_fetches_before_guarded_integration(remote, peer):
    (peer.root / "a.txt").write_bytes(b"staged\n")
    peer.add(["a.txt"])
    (peer.root / "a.txt").write_bytes(b"unstaged\n")
    before = peer.status()
    target = _commit(remote.server, {"a.txt": b"three\n"})

    (report,) = _fetch(peer, remote, branch="main")["reports"]
    assert report["snapshot_id"] == peer.get_ref(TRACKING) == target
    assert peer.status() == before
    target = _commit(remote.server, {"a.txt": b"four\n"})
    with pytest.raises(RuntimeError, match="uncommitted"):
        pull_remote(peer, s3_client=remote.client)
    assert peer.get_ref(TRACKING) == target
    assert peer.get_ref(LOCAL) == remote.tip
    assert (peer.root / "a.txt").read_bytes() == b"unstaged\n"

    assert pull_remote(peer, force=True, s3_client=remote.client)["status"] == "fast_forward"
    assert peer.get_ref(LOCAL) == target
    assert (peer.root / "a.txt").read_bytes() == b"four\n"
    assert pull_remote(peer, s3_client=remote.client)["status"] == "up_to_date"


def test_pull_requires_an_explicit_merge_after_divergence(remote, peer):
    local = _commit(peer, {"local.txt": b"local\n"})
    assert pull_remote(peer, s3_client=remote.client)["status"] == "already_ahead"
    target = _commit(remote.server, {"incoming.txt": b"incoming\n"})
    with pytest.raises(RuntimeError, match="diverged"):
        pull_remote(peer, s3_client=remote.client)
    assert peer.get_ref(TRACKING) == target
    assert peer.get_ref(LOCAL) == local
    assert not (peer.root / "incoming.txt").exists()

    report = pull_remote(peer, merge=True, s3_client=remote.client)
    assert report["status"].startswith("merged:")
    assert (peer.root / "local.txt").read_bytes() == b"local\n"
    assert (peer.root / "incoming.txt").read_bytes() == b"incoming\n"


def test_pull_uses_a_renamed_upstream(remote, peer):
    peer.branch_create("local")
    peer.checkout("local")
    peer.branch_set_upstream("local", "origin", "main")
    target = _commit(remote.server, {"a.txt": b"three\n"})
    assert pull_remote(peer, s3_client=remote.client)["status"] == "fast_forward"
    assert peer.get_ref("refs/heads/local") == peer.get_ref(TRACKING) == target
    assert peer.get_ref(LOCAL) == remote.tip
    assert "local" not in peer.remote_tracking_refs("origin")


def test_fetch_keeps_tag_and_prune_behavior(remote, peer):
    remote.server.branch_create("temp")
    _fetch(peer, remote)
    assert peer.get_ref("refs/remotes/origin/temp") == remote.tip
    remote.server.branch_delete("temp", force=True)
    remote.server.tag_create("baseline", remote.first, message="Checked geometry")
    report = _fetch(peer, remote, prune=True, tags=True)
    assert report["pruned"] == ["origin/temp"]
    assert peer.remote_tracking_refs("origin") == {"main": remote.tip}
    assert peer.tag_list() == remote.server.tag_list()


@pytest.mark.parametrize("failure", ["denied", "truncated"])
def test_interrupted_fetch_releases_its_pin_and_can_be_retried(remote, peer, failure):
    target = _commit(remote.server, {"a.txt": b"three\n", "new.bin": b"new" * 9000})

    def fail_after_first_page(path):
        return failure if path == READS[1] and remote.calls.count(READS) > 1 else None

    remote.before = fail_after_first_page
    with pytest.raises(RuntimeError):
        _fetch(peer, remote, branch="main")
    assert remote.calls.count(READS) == (2 if failure == "denied" else 4)
    assert set(remote.calls) == {METADATA, READS}
    assert peer.has_raw_blob("object", target)
    assert peer.get_ref(TRACKING) == remote.tip
    peer.gc(prune_now=True, confirmed=True)

    remote.before = None
    _fetch(peer, remote, branch="main")
    assert peer.get_ref(TRACKING) == target
    assert peer.read_snapshot_file(TRACKING, "new.bin") == b"new" * 9000


def test_competing_tracking_update_wins(remote, peer):
    target = _commit(remote.server, {"a.txt": b"three\n"})

    def move(path):
        if path == READS[1]:
            TalosRepository.open(peer.root).set_remote_ref("origin", "main", remote.first)

    remote.before = move
    with pytest.raises(RuntimeError, match="changed during fetch"):
        _fetch(peer, remote, branch="main")
    assert peer.get_ref(TRACKING) == remote.first
    remote.before = None
    _fetch(peer, remote, branch="main")
    assert peer.get_ref(TRACKING) == target


@pytest.mark.parametrize("capabilities", [(), (PROBE,)])
def test_batch_mode_stops_before_clone_without_batch_reads(tmp_path, monkeypatch, capabilities):
    with _serving(tmp_path, monkeypatch, capabilities) as remote:
        _commit(remote.server, {"a.txt": b"one\n"})
        with pytest.raises(RuntimeError, match="support"):
            clone_remote(remote.url, tmp_path / "clone", s3_client=remote.client)
        assert remote.calls == [METADATA]
        assert not (tmp_path / "clone").exists()


def test_missing_branch_stops_before_clone(remote, tmp_path):
    with pytest.raises((RuntimeError, ValueError)):
        clone_remote(remote.url, tmp_path / "clone", branch="absent", s3_client=remote.client)
    assert READS not in remote.calls
    assert not (tmp_path / "clone").exists()


@pytest.mark.parametrize("linked", [False, True])
def test_occupied_clone_destination_is_untouched(remote, tmp_path, linked):
    occupied = tmp_path / "occupied"
    occupied.mkdir()
    dest = occupied
    if linked:
        dest = tmp_path / "link"
        dest.symlink_to(occupied, target_is_directory=True)
    else:
        (occupied / "keep").write_text("mine")
    before = sorted(path.name for path in occupied.iterdir())
    with pytest.raises(ValueError, match="empty directory"):
        clone_remote(remote.url, dest, s3_client=remote.client)
    assert sorted(path.name for path in occupied.iterdir()) == before
    assert dest.is_symlink() is linked
    assert not remote.calls


class _Recorded:
    def __init__(self, inner, events):
        self.inner = inner
        self.events = events

    def __getattr__(self, name):
        method = getattr(self.inner, name)

        def call(*args):
            self.events.append(name)
            return method(*args)

        return call


@pytest.mark.parametrize("outcome", ["complete", "stale", "short", "closed"])
def test_receiver_pins_once_and_always_cancels(remote, tmp_path, outcome):
    repo = TalosRepository.init(tmp_path / "receiver")
    repo.remote_add("origin", remote.url)
    events = []
    recorded = _Recorded(repo, events)
    observed = SimpleNamespace(
        _native=_Recorded(repo._native, events),
        pin_gc=recorded.pin_gc,
        unpin_gc=recorded.unpin_gc,
    )
    backend = HttpRemoteBackend(remote.url, client=remote.client, token=remote.token)
    batch = open_batch(backend, limits=Limits(max_records=1), required=True)
    supplier = SimpleNamespace(read_pages=lambda keys: (page for page in ()))
    if outcome == "closed":
        batch.close()
    spec = {
        "remote": "origin",
        "branch": "main",
        "expected": remote.first if outcome == "stale" else None,
        "target": remote.tip,
        "selection": {"mode": "full"},
    }
    if outcome == "complete":
        report = receive_branch(observed, batch, spec)
        assert report["snapshot_id"] == repo.get_ref(TRACKING) == remote.tip
        assert repo.collect_sync_inventory(remote.tip) == remote.server.collect_sync_inventory(
            remote.tip
        )
    else:
        message = {"stale": "changed during fetch", "short": "ended before", "closed": "closed"}
        with pytest.raises(RuntimeError, match=message[outcome]):
            receive_branch(observed, supplier if outcome == "short" else batch, spec)
        assert repo.get_ref(TRACKING) is None
    assert batch.bytes_in_flight == 0
    assert events[0] == "pin_gc" and events[-1] == "unpin_gc"
    assert events.count("pin_gc") == events.count("unpin_gc") == 1
    assert events.count("_cancel_acquisition") == (outcome != "stale")
    assert events.count("_finish_acquisition") == (outcome == "complete")
    batch.close()
