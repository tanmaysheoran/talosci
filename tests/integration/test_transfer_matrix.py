import json
import sqlite3
from collections import Counter
from contextlib import closing
from dataclasses import dataclass, field
from functools import partial
from pathlib import Path
from typing import Any

import httpx
import pytest
from fastapi.testclient import TestClient
from talos_ci import TalosRepository
from talos_ci._native import NativeRepo
from talos_ci.remote import clone_remote, fetch_remote, pull_remote, push_remote
from talos_ci.remote.batch_http import BatchUnavailable
from talos_ci.remote.http import HttpRemoteBackend, RemoteHttpError
from talos_ci.remote.negotiation import KINDS, PROBE, READ, WRITE, Key, Outcome
from talos_ci.server import ServerSettings, create_app, publication, pulls, sync
from test_batch_push import _stored
from test_batch_server import _chunk
from test_hosted_mesh_merge import _grant_role
from test_storage_durability import _commit, _seed
from test_transfer_tls import hosted

ALL = (PROBE, READ, WRITE)
ORIGIN = "https://testserver"
URL = f"{ORIGIN}/wing"
BASE = "/v1/repos/wing"
REFS = ("PUT", f"{BASE}/refs")
MODE = "TALOS_TRANSFER_MODE"
GROUPED = "TALOS_GROUP_INSTALL"
PREFLIGHT = "TALOS_PUBLICATION_PREFLIGHT"
MAIN = "refs/heads/main"
FLAP = "refs/heads/design/flap"
TRACKING = "refs/remotes/origin/main"
TRACKING_FLAP = "refs/remotes/origin/design/flap"
FILES = {"wing.txt": b"one\n", "frame.bin": bytes(range(256)) * 20, "spare.txt": b"spare\n"}


@dataclass
class Site:
    data: Path
    repo: TalosRepository
    tokens: dict
    calls: list = field(default_factory=list)
    app: Any = None
    client: Any = None

    def serve(self, app):
        self.app = app
        self.client = TestClient(app, base_url=ORIGIN, raise_server_exceptions=False)
        self.client.event_hooks["request"].append(
            lambda request: self.calls.append((request.method, request.url.path))
        )

    def count(self, endpoint):
        return self.calls.count(("POST", f"{BASE}/transfer/{endpoint}"))

    def batched(self):
        return any("/transfer/" in path for _, path in self.calls)

    def blob_puts(self):
        blobs = tuple(f"{BASE}/{kind}s/" for kind in KINDS)
        return [path for method, path in self.calls if method == "PUT" and path.startswith(blobs)]


def open_site(tmp_path, monkeypatch, *, grouped="1", preflight="1", capabilities=ALL):
    monkeypatch.setenv(GROUPED, grouped)
    monkeypatch.setenv(PREFLIGHT, preflight)
    monkeypatch.setenv(MODE, "batch")
    app, token, repo = hosted(tmp_path / "host", capabilities)
    site = Site(tmp_path / "host", repo, {ORIGIN: token})
    monkeypatch.setattr("talos_ci.remote.http.credentials", lambda: site.tokens)
    site.serve(app)
    return site


def restart_site(site, monkeypatch, capabilities=(), switch="0"):
    monkeypatch.setenv(GROUPED, switch)
    monkeypatch.setenv(PREFLIGHT, switch)
    settings = ServerSettings(
        data_dir=site.data, accounts_enabled=True, transfer_capabilities=capabilities
    )
    site.serve(create_app(settings))
    site.calls.clear()


def publish_seed(tmp_path, site):
    source, first = _seed(tmp_path / "source", FILES)
    source.remote_add("origin", URL)
    push_remote(source, s3_client=site.client)
    return source, first


def watch_switches(monkeypatch):
    used = Counter()

    def watch(owner, name, label):
        original = getattr(owner, name)

        def call(*args):
            used[label] += 1
            return original(*args)

        monkeypatch.setattr(owner, name, call)

    watch(NativeRepo, "_install_chunk_page", "grouped")
    watch(publication, "verified_inventory", "preflight")
    watch(sync, "verified_inventory", "ordinary")
    return used


def receipts(repo, actor="owner"):
    return [
        (event["stage"], event["snapshot_id"])
        for event in reversed(repo.audit_summary(limit=0)["recent_events"])
        if event["event_kind"] in {"reference_update", "remote_push"} and event["actor_id"] == actor
    ]


def transitions(repo, branch="main"):
    return [(row["old_snapshot"], row["new_snapshot"]) for row in reversed(repo.reflog(branch))]


def inventory_keys(repo, revision):
    inventory = repo.collect_sync_inventory(revision)
    return {Key(kind, item) for kind in KINDS for item in inventory[f"{kind}s"]}


def held_keys(repo, keys):
    return {key for key in keys if repo.has_raw_blob(key.kind, key.hex)}


def pins(repo):
    with closing(sqlite3.connect(repo.root / ".talos/index.sqlite")) as db:
        return db.execute("SELECT count(*) FROM gc_pins").fetchone()[0]


def _checkout(repo, *names):
    status = repo.status()
    del status["tracking"]
    return status, [(repo.root / name).read_bytes() for name in names]


@pytest.mark.parametrize("preflight", ["0", "1"])
@pytest.mark.parametrize("grouped", ["0", "1"])
def test_server_combinations_publish_the_same_history_and_receipts(
    tmp_path, monkeypatch, grouped, preflight
):
    used = watch_switches(monkeypatch)
    site = open_site(tmp_path, monkeypatch, grouped=grouped, preflight=preflight)
    source, first = publish_seed(tmp_path, site)
    push = partial(push_remote, source, s3_client=site.client)
    source.branch_create("design/flap")
    source.checkout("design/flap")
    displaced = _commit(source, {"wing.txt": b"flap\n"}, "flap")
    push()
    source.branch_create("retry", first)
    source.checkout("retry")
    replacement = _commit(source, {"wing.txt": b"slat\n"}, "slat")
    source.branch_set_upstream("retry", "origin", "design/flap")
    with pytest.raises(RuntimeError, match="history absent"):
        push()
    push(force_with_lease=True)
    source.tag_create("release/v1", message="Checked geometry")
    push(tags=True)

    assert site.count("write") and not site.blob_puts()
    assert used == Counter(
        grouped=3 * (grouped == "1"),
        preflight=4 * (preflight == "1"),
        ordinary=4 * (preflight == "0"),
    )
    heads = {"main": first, "design/flap": replacement}
    published = [
        ("remote_push", first),
        ("push", first),
        ("remote_push", displaced),
        ("push", displaced),
        ("remote_force_with_lease", replacement),
        ("push", replacement),
    ]
    assert {row["name"]: row["target"] for row in site.repo.branches()} == heads
    assert site.repo.tag_list() == source.tag_list()
    assert receipts(site.repo) == published

    site.repo.lock("spare.txt", owner="other")
    locks = site.repo.status()["locks"]
    (source.root / "spare.txt").unlink()
    source.add(["spare.txt"])
    removal = source.commit("remove a locked file")
    with pytest.raises(RemoteHttpError) as caught:
        push()
    assert caught.value.status_code == 423
    assert site.repo.has_raw_blob("object", removal)
    assert site.repo.get_ref(FLAP) == source.get_ref(TRACKING_FLAP) == replacement
    assert site.repo.status()["locks"] == locks
    assert receipts(site.repo) == published
    assert site.repo.audit_verify()["valid"]

    reports = []
    for mode in ("batch", "legacy"):
        monkeypatch.setenv(MODE, mode)
        site.calls.clear()
        clone, report = clone_remote(
            URL, tmp_path / mode, branch="design/flap", s3_client=site.client
        )
        assert site.batched() == (mode == "batch")
        reports.append(report)
        offline = TalosRepository.open(clone.root)
        assert offline.remote_tracking_refs("origin") == heads
        assert _stored(offline, replacement) == _stored(source, replacement)
        assert offline.read_snapshot_file(first, "wing.txt") == b"one\n"
        assert (offline.root / "wing.txt").read_bytes() == b"slat\n"
        assert not offline.has_raw_blob("object", displaced)
    assert reports[0] == reports[1]


def test_linked_worktree_sync_leaves_the_primary_checkout_alone(tmp_path, monkeypatch):
    site = open_site(tmp_path, monkeypatch)
    source, first = publish_seed(tmp_path, site)
    primary, _ = clone_remote(URL, tmp_path / "primary", s3_client=site.client)
    primary.branch_create("design/flap")
    primary.worktree_add(tmp_path / "linked", "design/flap")
    linked = TalosRepository.open(tmp_path / "linked")
    (primary.root / "spare.txt").write_bytes(b"staged\n")
    primary.add(["spare.txt"])
    (primary.root / "spare.txt").write_bytes(b"unstaged\n")
    (primary.root / "notes.txt").write_bytes(b"untracked\n")
    before = _checkout(primary, "wing.txt", "spare.txt", "notes.txt")

    flap = _commit(linked, {"wing.txt": b"flap\n"}, "flap")
    site.calls.clear()
    assert push_remote(linked, s3_client=site.client)["branch"] == "design/flap"
    assert site.count("write") and not site.blob_puts()
    assert site.repo.get_ref(FLAP) == primary.get_ref(TRACKING_FLAP) == flap
    assert _checkout(primary, "wing.txt", "spare.txt", "notes.txt") == before

    advanced = _commit(source, {"wing.txt": b"two\n"}, "advance main")
    push_remote(source, s3_client=site.client)
    with pytest.raises(RuntimeError, match="checked out at"):
        pull_remote(linked, "origin", branch="main", s3_client=site.client)
    assert linked.get_ref(TRACKING) == primary.get_ref(TRACKING) == advanced
    assert primary.get_ref(MAIN) == first
    assert (linked.current_branch(), linked.resolve_rev("HEAD")) == ("design/flap", flap)
    assert (linked.root / "wing.txt").read_bytes() == b"flap\n"
    assert _checkout(primary, "wing.txt", "spare.txt", "notes.txt") == before
    assert pins(primary) == 0


@pytest.mark.parametrize(
    ("statement", "status"),
    [
        ("DELETE FROM repo_members WHERE username = 'writer'", 403),
        ("UPDATE repo_members SET role = 'read' WHERE username = 'writer'", 403),
        ("DELETE FROM tokens WHERE username = 'writer'", 401),
    ],
    ids=["removed", "reader", "token"],
)
def test_access_lost_after_the_upload_blocks_publication(tmp_path, monkeypatch, statement, status):
    used = watch_switches(monkeypatch)
    site = open_site(tmp_path, monkeypatch)
    accounts = site.app.state.accounts
    accounts.add_user("writer", "writer password")

    def grant():
        _grant_role(site.app, "writer", "wing", "write")
        site.tokens[ORIGIN] = accounts.issue_token("writer", "sync")["token"]

    def revoke(request):
        if request.method == "PUT":
            with accounts.connect() as db:
                assert db.execute(statement).rowcount == 1

    grant()
    source, tip = _seed(tmp_path / "source", FILES)
    source.remote_add("origin", URL)
    source.branch_create("design/flap")
    push = partial(push_remote, source, s3_client=site.client)
    site.client.event_hooks["request"].append(revoke)
    with pytest.raises(RemoteHttpError) as caught:
        push(branch="design/flap")
    assert caught.value.status_code == status
    assert site.count("write") == 3 and used == Counter(grouped=1)
    assert site.calls[-1] == REFS and site.calls.count(REFS) == 1
    keys = inventory_keys(source, tip)
    assert held_keys(site.repo, keys) == keys
    assert site.repo.branches() == [] and source.get_ref(TRACKING_FLAP) is None
    assert receipts(site.repo, "writer") == []

    site.client.event_hooks["request"].remove(revoke)
    grant()
    site.calls.clear()
    push(branch="design/flap")
    assert site.count("write") == 0
    assert site.repo.get_ref(FLAP) == source.get_ref(TRACKING_FLAP) == tip
    with pytest.raises(RemoteHttpError, match="admin access is required") as caught:
        push(branch="main")
    assert caught.value.status_code == 403
    assert site.repo.get_ref(MAIN) is None
    assert receipts(site.repo, "writer") == [("remote_push", tip), ("push", tip)]
    assert site.repo.audit_verify()["valid"]


@pytest.mark.parametrize("event", ["audit", "storage", "notification", "reply"])
def test_failure_after_the_branch_update_never_publishes_twice(
    tmp_path, monkeypatch, request, event
):
    site = open_site(tmp_path, monkeypatch)
    source, first = publish_seed(tmp_path, site)
    target = _commit(source, {"wing.txt": b"two\n"}, "second")
    error = RuntimeError("unavailable")
    if event == "storage":
        error = request.getfixturevalue("storage_failure")
    faults = []

    def fail(*_args, **_options):
        faults.append(event)
        raise error

    def lose(response):
        if response.request.method == "PUT":
            faults.append(event)
            assert response.status_code == 200
            raise httpx.ReadTimeout("lost reply")

    site.calls.clear()
    with monkeypatch.context() as patch:
        if event == "reply":
            site.client.event_hooks["response"].append(lose)
        elif event == "notification":
            patch.setattr(pulls, "on_branch_updated", fail)
        else:
            patch.setattr(TalosRepository, "record_push", fail)
        with pytest.raises(RuntimeError, match=f"uncertain; observed {target}"):
            push_remote(source, s3_client=site.client)
    site.client.event_hooks["response"].clear()
    assert faults == [event] and site.calls.count(REFS) == 1
    assert site.repo.get_ref(MAIN) == target
    assert source.get_ref(TRACKING) == first
    history = [(None, first), (first, target)]
    assert transitions(site.repo) == history
    recorded = [("remote_push", target)]
    if event in {"notification", "reply"}:
        recorded.append(("push", target))
    assert receipts(site.repo)[2:] == recorded

    fetch_remote(source, "origin", branch="main", s3_client=site.client)
    assert source.get_ref(TRACKING) == target
    site.calls.clear()
    push_remote(source, s3_client=site.client)
    assert site.count("write") == 0 and not site.blob_puts()
    assert transitions(site.repo) == history
    assert receipts(site.repo).count(("remote_push", target)) == 1
    assert site.repo.audit_verify()["valid"]


def test_disabled_server_serves_and_collects_candidate_data_for_legacy_clients(
    tmp_path, monkeypatch, cli
):
    used = watch_switches(monkeypatch)
    site = open_site(tmp_path, monkeypatch)
    source, first = publish_seed(tmp_path, site)
    source.branch_create("design/flap")
    source.checkout("design/flap")
    dropped = _commit(source, {"wing.txt": b"flap\n"}, "flap")
    push_remote(source, s3_client=site.client)
    orphan = _chunk(b"abandoned upload")
    backend = HttpRemoteBackend(URL, client=site.client)
    assert backend.batch(required=True).write_page([orphan]) == (Outcome.STORED,)
    backend.close()
    site.repo.branch_delete("design/flap", force=True)
    assert used == Counter(grouped=3, preflight=2)

    restart_site(site, monkeypatch)
    source.checkout("main")
    second = _commit(source, {"wing.txt": b"two\n"}, "second")
    with pytest.raises(BatchUnavailable, match="support"):
        push_remote(source, s3_client=site.client)
    assert site.calls == [("GET", BASE)]

    assert site.repo.gc()["chunks_removed"] == 1
    assert not site.repo.has_raw_blob("chunk", orphan.key.hex)
    assert site.repo.read_snapshot_file(dropped, "wing.txt") == b"flap\n"
    site.repo.gc(prune_now=True, confirmed=True)
    assert not site.repo.has_raw_blob("object", dropped)

    monkeypatch.setenv(MODE, "legacy")
    clone, _ = clone_remote(URL, tmp_path / "clone", s3_client=site.client)
    assert _stored(clone, first) == _stored(source, first)
    assert {name: (clone.root / name).read_bytes() for name in FILES} == FILES
    assert not json.loads(cli(clone.root, "fsck", "--json"))["errors"]
    push_remote(source, s3_client=site.client)
    assert site.blob_puts() and not site.batched()
    assert used == Counter(grouped=3, preflight=2, ordinary=1)

    restart_site(site, monkeypatch, ALL, "1")
    monkeypatch.setenv(MODE, "batch")
    fetch_remote(clone, "origin", branch="main", s3_client=site.client)
    assert site.count("read")
    assert clone.get_ref(TRACKING) == site.repo.get_ref(MAIN) == second
    assert clone.read_snapshot_file(TRACKING, "wing.txt") == b"two\n"
    assert transitions(site.repo) == [(None, first), (first, second)]
    assert site.repo.audit_verify()["valid"]
