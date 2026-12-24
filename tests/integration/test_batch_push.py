import os
import random
from collections import Counter
from contextlib import ExitStack
from dataclasses import dataclass, field
from functools import partial
from typing import Any

import httpx
import pytest
from talos_ci import TalosRepository, blake3_hex
from talos_ci.remote import batch_http, clone_remote, push_remote
from talos_ci.remote.batch_http import BatchHttp, WriteUncertain
from talos_ci.remote.http import RemoteHttpError
from talos_ci.remote.negotiation import PROBE, READ, WRITE, Limits
from test_storage_durability import _alternate_layouts, _commit, _seed
from test_transfer_tls import hosted, serve_tls

ALL = (PROBE, READ, WRITE)
TRACKING = "refs/remotes/origin/main"


@dataclass
class Site:
    host: TalosRepository
    url: str = ""
    client: Any = None
    calls: list = field(default_factory=list)
    lose_write_reply: bool = False

    def count(self, endpoint):
        return self.calls.count(("POST", f"/v1/repos/wing/transfer/{endpoint}"))

    def single_blobs(self):
        prefixes = tuple(f"/v1/repos/wing/{kind}/" for kind in ("chunks", "layouts", "objects"))
        return [call for call in self.calls if call[1].startswith(prefixes)]


@pytest.fixture
def connect(tmp_path, monkeypatch):
    saved = {}
    monkeypatch.setattr("talos_ci.remote.http.credentials", lambda: saved)

    with ExitStack() as stack:

        def open_site(name, capabilities=ALL):
            root = tmp_path / name
            app, token, host = hosted(root, capabilities)
            site = Site(host)

            async def discard(_message):
                pass

            async def monitor(scope, receive, send):
                site.calls.append((scope["method"], scope["path"]))
                if not (site.lose_write_reply and scope["path"].endswith("/transfer/write")):
                    await app(scope, receive, send)
                    return
                await app(scope, receive, discard)
                headers = [(b"content-type", b"application/json"), (b"content-length", b"4096")]
                await send({"type": "http.response.start", "status": 200, "headers": headers})
                await send({"type": "http.response.body", "body": b"{", "more_body": True})

            site.url, context = stack.enter_context(serve_tls(root, monitor))
            client = httpx.Client(verify=context, trust_env=False, timeout=120)
            site.client = stack.enter_context(client)
            saved[site.url.removesuffix("/wing")] = token
            return site

        yield open_site


@pytest.fixture
def push(monkeypatch):
    def run(repo, site, mode="batch", **options):
        monkeypatch.setenv("TALOS_TRANSFER_MODE", mode)
        site.calls.clear()
        report = push_remote(repo, site.url, s3_client=site.client, **options)
        report.pop("remote")
        return report

    return run


def _limit(monkeypatch, **limits):
    opened = partial(batch_http.open_batch, limits=Limits(**limits))
    monkeypatch.setattr(batch_http, "open_batch", opened)


def _stored(host, branch="main"):
    inventory = host.collect_sync_inventory(branch)
    return inventory, {
        (kind, item): host.export_raw_blob(kind, item)
        for kind in ("chunk", "layout", "object")
        for item in inventory[kind + "s"]
    }


def _chunk_path(repo, chunk):
    return repo.root / ".talos/store/chunks" / chunk[:2] / chunk[2:4] / f"{chunk}.chk"


def _before_write(monkeypatch, kind, action):
    original = BatchHttp.write_page
    pages = []

    def write(self, records):
        if records[0].key.kind == kind:
            if not pages:
                action()
            pages.append([record.key.hex for record in records])
        return original(self, records)

    monkeypatch.setattr(BatchHttp, "write_page", write)
    return pages


@pytest.mark.parametrize("limits", [{}, {"max_probe_keys": 3, "max_records": 2}])
def test_batch_reports_and_stored_history_match_legacy(
    tmp_path, connect, push, monkeypatch, limits
):
    _limit(monkeypatch, **limits)
    sites = {mode: connect(mode) for mode in ("legacy", "batch")}
    source, tip = _seed(tmp_path / "source")
    steps = [tip, tip]
    for step in range(3):
        if step == 2:
            steps.append(_commit(source, {"a.txt": b"two\n", "same.txt": b"one\n", "empty": b""}))
        reports = {mode: push(source, site, mode) for mode, site in sites.items()}
        assert reports["batch"] == reports["legacy"]
        assert reports["batch"]["snapshot_id"] == steps[step]
        assert _stored(sites["batch"].host) == _stored(sites["legacy"].host)
        assert sites["legacy"].count("probe") == 0
        assert sites["batch"].count("probe") > 0
        assert sites["batch"].single_blobs() == []
        assert (sites["batch"].count("write") == 0) == (step == 1)
    assert reports["batch"]["layouts_skipped"] and reports["batch"]["layouts_transferred"]
    for site in sites.values():
        assert site.host.get_ref("refs/heads/main") == source.get_ref(TRACKING) == steps[-1]
        assert site.host.audit_verify()["valid"]


def test_shared_chunks_keep_the_repeated_legacy_count(tmp_path, connect, push):
    sites = {mode: connect(mode) for mode in ("legacy", "batch")}
    shared = random.Random(41).randbytes(12 * 1024 * 1024)
    first = shared + b"first"
    source, _ = _seed(tmp_path / "source", {"first.bin": first})
    for mode, site in sites.items():
        push(source, site, mode)
    second = next(
        data
        for data in (shared + str(value).encode() for value in range(1000))
        if blake3_hex(data) < blake3_hex(first)
    )
    _commit(source, {"second.bin": second})
    reports = {mode: push(source, site, mode) for mode, site in sites.items()}
    assert reports["batch"] == reports["legacy"]
    total = len(source.collect_sync_inventory("main")["chunks"])
    assert reports["batch"]["chunks_skipped"] > total - reports["batch"]["chunks_transferred"]


def test_more_than_one_window_of_each_kind_uses_bounded_requests(tmp_path, connect, push):
    site = connect("batch")
    files = {f"{index:04}.txt": f"value {index}\n".encode() for index in range(2049)}
    source, tip = _seed(tmp_path / "source", files)
    report = push(source, site)
    inventory, blobs = _stored(source)
    assert _stored(site.host) == (inventory, blobs)
    assert len(inventory["layouts"]) == len(inventory["chunks"]) == 2049
    assert len(inventory["objects"]) > 2049
    for kind in ("chunks", "layouts", "objects"):
        assert report[f"{kind}_transferred"] == len(inventory[kind])
    assert report["bytes_transferred"] == sum(map(len, blobs.values()))
    assert [site.count(name) for name in ("probe", "read", "write")] == [6, 0, 15]
    assert site.host.get_ref("refs/heads/main") == tip


def test_existing_remote_layout_is_kept_when_encodings_differ(tmp_path, connect, push):
    plain, meshed, _, content, wing = _alternate_layouts(tmp_path)
    meshed.branch_create("peer")
    meshed.checkout("peer")
    reports = {}
    for mode in ("legacy", "batch"):
        site = connect(mode)
        push(plain, site, mode)
        reports[mode] = push(meshed, site, mode)
        selected = site.host.export_raw_blob("layout", content)
        assert selected == plain.export_raw_blob("layout", content)
        assert site.host.read_snapshot_file("peer", "wing.stl") == wing
    assert reports["batch"] == reports["legacy"]
    assert reports["batch"]["layouts_skipped"] == 1
    assert reports["batch"]["chunks_transferred"] == 0


@pytest.mark.parametrize("complete", [True, False])
def test_layout_race_accepts_only_a_complete_winner(tmp_path, connect, push, monkeypatch, complete):
    plain, meshed, _, content, wing = _alternate_layouts(tmp_path)
    tip = _commit(meshed, {f"{value}.txt": str(value).encode() for value in range(8)})
    site = connect("batch")
    winner = plain.export_raw_blob("layout", content)

    def race():
        if complete:
            for chunk in plain.collect_sync_inventory("main")["chunks"]:
                payload = plain.export_raw_blob("chunk", chunk)
                site.host.import_raw_blob("chunk", chunk, payload)
        site.host.import_raw_blob("layout", content, winner)

    pages = _before_write(monkeypatch, "layout", race)
    if complete:
        report = push(meshed, site)
        inventory = meshed.collect_sync_inventory(tip)
        assert report["layouts_skipped"] == 1
        assert report["layouts_transferred"] == len(inventory["layouts"]) - 1
        assert len(pages) <= 3
        assert Counter(key for page in pages for key in page)[content] == 1
        assert site.host.read_snapshot_file("main", "wing.stl") == wing
        assert site.host.get_ref("refs/heads/main") == tip
    else:
        with pytest.raises(RuntimeError, match="Concurrent remote layout .* is missing chunk"):
            push(meshed, site)
        assert len(pages) == 1
        assert site.host.get_ref("refs/heads/main") is None
        assert meshed.get_ref(TRACKING) is None
    assert site.host.export_raw_blob("layout", content) == winner


def test_chunk_encoding_conflict_is_terminal(tmp_path, connect, push, monkeypatch):
    data = b"compressible " * 200
    source, _ = _seed(tmp_path / "source", {"a.txt": data})
    site = connect("batch")
    pages = _before_write(
        monkeypatch,
        "chunk",
        lambda: site.host.import_raw_blob("chunk", blake3_hex(data), b"\0" + data),
    )
    with pytest.raises(RemoteHttpError) as caught:
        push(source, site)
    assert caught.value.status_code == 409
    assert len(pages) == site.count("write") == 1
    assert site.host.get_ref("refs/heads/main") is None


def test_lost_write_reply_is_checked_once_and_needs_a_new_push(tmp_path, connect, push):
    source, tip = _seed(tmp_path / "source")
    site = connect("batch")
    site.lose_write_reply = True
    with pytest.raises(WriteUncertain, match="2 of 2 items present.*Run the push again"):
        push(source, site)
    assert site.count("write") == 1
    assert [path.rsplit("/", 1)[1] for _, path in site.calls[-2:]] == ["write", "probe"]
    assert not any(method == "PUT" for method, _ in site.calls)
    assert site.host.get_ref("refs/heads/main") is None
    assert source.get_ref(TRACKING) is None
    site.lose_write_reply = False
    report = push(source, site)
    assert (report["chunks_skipped"], report["chunks_transferred"]) == (2, 0)
    assert site.host.get_ref("refs/heads/main") == source.get_ref(TRACKING) == tip


def test_storage_failure_stops_the_push_without_a_retry(tmp_path, connect, push):
    if not hasattr(os, "geteuid") or os.geteuid() == 0:
        pytest.skip("Needs enforced file permissions")
    source, tip = _seed(tmp_path / "source")
    site = connect("batch")
    chunks = site.host.root / ".talos/store/chunks"
    chunks.chmod(0o500)
    try:
        with pytest.raises(RemoteHttpError) as caught:
            push(source, site)
    finally:
        chunks.chmod(0o700)
    assert caught.value.status_code == 500
    assert site.count("write") == 1
    assert site.host.get_ref("refs/heads/main") is None
    assert push(source, site)["snapshot_id"] == tip


def test_oversized_blob_uses_one_individual_upload(tmp_path, connect, push, monkeypatch):
    data = os.urandom(20_000)
    source, _ = _seed(tmp_path / "source", {"a.txt": b"small", "large.bin": data})
    legacy, batch = connect("legacy"), connect("batch")
    expected = push(source, legacy, "legacy")
    _limit(monkeypatch, max_body_bytes=8192)
    assert push(source, batch) == expected
    assert batch.single_blobs() == [("PUT", f"/v1/repos/wing/chunks/{blake3_hex(data)}")]
    assert _stored(batch.host) == _stored(legacy.host)


def test_remote_only_lazy_chunk_is_reused_and_a_hole_blocks_publication(
    tmp_path, connect, push, monkeypatch
):
    site = connect("batch")
    source = TalosRepository.init(tmp_path / "source")
    _commit(source, {"mesh.txt": b"heavy contents"}, lazy=True)
    push(source, site)
    monkeypatch.setenv("TALOS_TRANSFER_MODE", "legacy")
    peer, _ = clone_remote(site.url, tmp_path / "peer", lazy=True, s3_client=site.client)
    peer.branch_create("peer")
    peer.checkout("peer", lazy=True)
    (chunk,) = peer.collect_sync_inventory("peer")["chunks"]
    assert not peer.has_raw_blob("chunk", chunk)
    report = push(peer, site)
    assert (report["chunks_skipped"], report["chunks_transferred"]) == (1, 0)
    _chunk_path(site.host, chunk).unlink()
    peer.branch_create("missing")
    with pytest.raises(RuntimeError, match="unavailable locally and on the remote"):
        push(peer, site, branch="missing")
    assert site.count("write") == 0
    assert site.host.get_ref("refs/heads/missing") is None
    repaired = push(source, site)
    assert (repaired["chunks_transferred"], repaired["layouts_skipped"]) == (1, 1)
    assert site.host.read_snapshot_file("main", "mesh.txt") == b"heavy contents"


def test_branch_moved_during_upload_is_not_overwritten(tmp_path, connect, push, monkeypatch):
    source, first = _seed(tmp_path / "source")
    second = _commit(source, {"a.txt": b"two\n"})
    site = connect("batch")
    push(source, site)
    _commit(source, {"a.txt": b"three\n"})

    def move():
        assert site.host.compare_and_swap_branch("main", second, first)

    pages = _before_write(monkeypatch, "object", move)
    with pytest.raises(RemoteHttpError) as caught:
        push(source, site)
    assert caught.value.status_code == 409
    assert pages
    assert site.host.get_ref("refs/heads/main") == first
    assert source.get_ref(TRACKING) == second


@pytest.mark.parametrize("missing", ALL)
def test_partial_support_is_refused_before_any_upload(tmp_path, connect, push, missing):
    source, _ = _seed(tmp_path / "source")
    site = connect("batch", tuple(name for name in ALL if name != missing))
    with pytest.raises(RuntimeError):
        push(source, site)
    assert site.count("write") == 0
    assert not any(method == "PUT" for method, _ in site.calls)
    assert site.host.get_ref("refs/heads/main") is None
