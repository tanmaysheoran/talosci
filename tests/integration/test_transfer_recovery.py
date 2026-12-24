import math
import random
from collections import Counter
from types import SimpleNamespace

import pytest
from talos_ci import TalosRepository
from talos_ci.remote import clone_remote, pull_remote, push_remote
from talos_ci.remote.batch_http import BatchHttp
from talos_ci.remote.negotiation import SUBSET
from talos_ci.remote.subset import clone_subset_http, deepen_http
from talos_ci.server import transfer_limits
from test_batch_push import _limit, _stored
from test_storage_durability import _commit
from test_transfer_matrix import (
    ALL,
    BASE,
    MAIN,
    MODE,
    REFS,
    TRACKING,
    URL,
    held_keys,
    inventory_keys,
    open_site,
    pins,
    publish_seed,
    receipts,
    restart_site,
    transitions,
    watch_switches,
)

PAGE_KEYS = 2
PARTS = 12


def _server_state(site):
    repo = site.repo
    return {
        "branches": repo.branches(),
        "tags": repo.tag_list(),
        "locks": repo.status()["locks"],
        "reflog": repo.reflog(all=True),
        "audit": repo.audit_summary(limit=0)["recent_events"],
    }


def _client_state(repo):
    names = ("wing.txt", "notes.txt")
    return {
        "status": repo.status(),
        "tracking": repo.remote_tracking_refs("origin"),
        "reflog": repo.reflog(all=True),
        "files": {name: (repo.root / name).read_bytes() for name in names},
    }


def _assert_released(repo):
    assert pins(repo) == 0
    assert transfer_limits.gate.usage == (0, 0, 0)


def _interrupt_upload(tmp_path, monkeypatch, percent):
    used = watch_switches(monkeypatch)
    site = open_site(tmp_path, monkeypatch)
    source, first = publish_seed(tmp_path, site)
    site.repo.lock("spare.txt", owner="other")
    parts = {f"part{i:02}.bin": random.Random(i).randbytes(1024) for i in range(PARTS)}
    target = _commit(source, parts, "add parts")
    (source.root / "wing.txt").write_bytes(b"staged\n")
    source.add(["wing.txt"])
    (source.root / "wing.txt").write_bytes(b"unstaged\n")
    (source.root / "notes.txt").write_bytes(b"untracked\n")
    fresh = inventory_keys(source, target) - inventory_keys(source, first)
    limit = math.ceil(len(fresh) * percent / 100)
    server, client = _server_state(site), _client_state(source)
    sent, batches = [], []
    original = BatchHttp.write_page

    def write(batch, records):
        batches.append(batch)
        sent.extend(record.key for record in records)
        return original(batch, records)

    def cancel(response):
        if response.request.url.path.endswith("/transfer/write") and len(sent) >= limit:
            assert response.status_code == 200
            raise KeyboardInterrupt

    site.calls.clear()
    site.client.event_hooks["response"].append(cancel)
    with monkeypatch.context() as patch:
        _limit(patch, max_records=PAGE_KEYS)
        patch.setattr(BatchHttp, "write_page", write)
        with pytest.raises(KeyboardInterrupt):
            push_remote(source, s3_client=site.client)
    site.client.event_hooks["response"].remove(cancel)

    assert limit <= len(sent) < min(limit + PAGE_KEYS, len(fresh))
    assert site.count("write") == math.ceil(len(sent) / PAGE_KEYS)
    assert REFS not in site.calls and not site.blob_puts()
    assert held_keys(site.repo, fresh) == set(sent)
    assert _server_state(site) == server
    assert _client_state(source) == client
    assert batches[-1].closed and batches[-1].bytes_in_flight == 0
    _assert_released(source)
    kinds = Counter(key.kind for key in sent)
    assert used == Counter(grouped=1 + kinds["chunk"] // PAGE_KEYS, preflight=1)
    site.calls.clear()
    return SimpleNamespace(
        site=site,
        source=TalosRepository.open(source.root),
        first=first,
        target=target,
        fresh=fresh,
        sent=sent,
        kinds=kinds,
        used=used,
        locks=server["locks"],
        files=client["files"],
    )


def _transferred(report):
    return sum(report[f"{kind}s_transferred"] for kind in ("chunk", "layout", "object"))


def _assert_completed(cut):
    repo, source = cut.site.repo, cut.source
    assert repo.get_ref(MAIN) == source.get_ref(TRACKING) == cut.target
    assert _stored(repo) == _stored(source)
    assert transitions(repo) == [(None, cut.first), (cut.first, cut.target)]
    assert receipts(repo)[2:] == [("remote_push", cut.target), ("push", cut.target)]
    assert repo.status()["locks"] == cut.locks
    assert repo.audit_verify()["valid"]
    assert {name: (source.root / name).read_bytes() for name in cut.files} == cut.files
    assert [row["path"] for row in source.status()["staged"]] == ["wing.txt"]
    _assert_released(source)


@pytest.mark.parametrize(("percent", "kind"), [(10, "chunk"), (50, "layout"), (90, "object")])
def test_cancelled_upload_changes_nothing_visible_and_resends_only_the_rest(
    tmp_path, monkeypatch, percent, kind
):
    cut = _interrupt_upload(tmp_path, monkeypatch, percent)
    assert cut.sent[-1].kind == kind
    report = push_remote(cut.source, s3_client=cut.site.client)
    assert report["snapshot_id"] == cut.target
    assert _transferred(report) == len(cut.fresh) - len(cut.sent)
    left = {key.kind for key in cut.fresh - set(cut.sent)}
    assert cut.site.count("write") == len(left)
    assert not cut.site.blob_puts()
    assert cut.used["preflight"] == 2 and not cut.used["ordinary"]
    _assert_completed(cut)


@pytest.mark.parametrize("collected", [False, True])
def test_cancelled_upload_completes_over_legacy_after_the_switch_off(
    tmp_path, monkeypatch, collected
):
    cut = _interrupt_upload(tmp_path, monkeypatch, 50)
    site = cut.site
    before = Counter(cut.used)
    restart_site(site, monkeypatch)
    if collected:
        removed = site.repo.gc(prune_now=True, confirmed=True)
        assert removed["chunks_removed"] == cut.kinds["chunk"]
        assert removed["layouts_removed"] == cut.kinds["layout"]
        assert removed["objects_removed"] == cut.kinds["layout"] + cut.kinds["object"]
        assert not held_keys(site.repo, cut.fresh)
        assert site.repo.read_snapshot_file("main", "wing.txt") == b"one\n"

    monkeypatch.setenv(MODE, "auto")
    report = push_remote(cut.source, s3_client=site.client)
    expected = len(cut.fresh) - (0 if collected else len(cut.sent))
    assert _transferred(report) == len(site.blob_puts()) == expected
    assert ("GET", BASE) in site.calls and not site.batched()
    assert cut.used == before + Counter(ordinary=1)
    _assert_completed(cut)

    monkeypatch.setenv(MODE, "legacy")
    clone, _ = clone_remote(URL, tmp_path / "clone", s3_client=site.client)
    assert _stored(clone) == _stored(cut.source)
    assert (clone.root / "wing.txt").read_bytes() == b"one\n"


@pytest.mark.parametrize("moved", [False, True])
def test_cancelled_acknowledgment_reconciles_after_the_switch_off(tmp_path, monkeypatch, moved):
    site = open_site(tmp_path, monkeypatch)
    source, first = publish_seed(tmp_path, site)
    site.repo.lock("wing.txt", owner="owner")
    site.repo.lock("spare.txt", owner="other")
    locks = site.repo.status()["locks"]
    target = _commit(source, {"wing.txt": b"two\n"}, "second")

    def cancel(response):
        if response.request.method == "PUT":
            assert response.status_code == 200
            raise KeyboardInterrupt

    site.calls.clear()
    site.client.event_hooks["response"].append(cancel)
    with pytest.raises(KeyboardInterrupt):
        push_remote(source, s3_client=site.client)
    assert site.count("write") and site.calls[-1] == REFS and site.calls.count(REFS) == 1
    assert site.repo.get_ref(MAIN) == target
    assert source.get_ref(TRACKING) == first
    assert receipts(site.repo)[2:] == [("remote_push", target), ("push", target)]
    _assert_released(source)

    restart_site(site, monkeypatch)
    monkeypatch.setenv(MODE, "legacy")
    source = TalosRepository.open(source.root)
    newest = target
    history = [(None, first), (first, target)]
    if moved:
        peer, _ = clone_remote(URL, tmp_path / "peer", s3_client=site.client)
        newest = _commit(peer, {"frame.bin": b"moved\n"}, "third")
        push_remote(peer, s3_client=site.client)
        history.append((target, newest))
        site.calls.clear()
        with pytest.raises(RuntimeError, match="history absent"):
            push_remote(source, s3_client=site.client)
        assert all(method == "GET" for method, _ in site.calls)
        assert source.get_ref(TRACKING) == first
        assert pull_remote(source, s3_client=site.client)["status"] == "fast_forward"
        assert (source.root / "frame.bin").read_bytes() == b"moved\n"
    else:
        assert _transferred(push_remote(source, s3_client=site.client)) == 0
        assert not site.blob_puts()
    assert not site.batched()
    assert site.repo.get_ref(MAIN) == source.get_ref(TRACKING) == newest
    assert transitions(site.repo) == history
    assert receipts(site.repo).count(("remote_push", target)) == 1
    assert site.repo.status()["locks"] == locks
    assert site.repo.gc(prune_now=True, confirmed=True)["chunks_removed"] == 0
    assert _stored(site.repo) == _stored(source)
    assert site.repo.audit_verify()["valid"]


def test_cancelled_deepen_keeps_promises_through_rollback_and_completes(tmp_path, monkeypatch):
    site = open_site(tmp_path, monkeypatch, capabilities=(*ALL, SUBSET))
    source, first = publish_seed(tmp_path, site)
    second = _commit(source, {"wing.txt": b"two\n"}, "second")
    tip = _commit(source, {"wing.txt": b"three\n"}, "third")
    push_remote(source, s3_client=site.client)
    clone_subset_http(URL, tmp_path / "partial", "main", 1, True, client=site.client)
    partial = TalosRepository.open(tmp_path / "partial")
    (partial.root / "notes.txt").write_bytes(b"mine\n")

    def state(repo):
        return {
            "promises": (repo.root / ".talos/promises-v1.json").read_bytes(),
            "tracking": repo.remote_tracking_refs("origin"),
            "history": [row["id"] for row in repo.log(TRACKING)],
            "status": repo.status(),
        }

    def cancel(_response):
        if site.count("read") == 2:
            raise KeyboardInterrupt

    before = state(partial)
    assert before["history"] == [tip]
    keys = inventory_keys(source, tip)
    missing = keys - held_keys(partial, keys)
    site.calls.clear()
    site.client.event_hooks["response"].append(cancel)
    with pytest.raises(KeyboardInterrupt):
        deepen_http(partial, "origin", "main", None, client=site.client)
    arrived = held_keys(partial, missing)
    assert arrived and arrived != missing
    assert state(partial) == before
    _assert_released(partial)
    with pytest.raises(RuntimeError, match="unshallow"):
        partial.gc(prune_now=True, confirmed=True)

    restart_site(site, monkeypatch, ALL, "1")
    with pytest.raises(RuntimeError, match="subset-v1"):
        deepen_http(partial, "origin", "main", None, client=site.client)
    assert site.calls == [("GET", BASE)]
    assert state(partial) == before

    restart_site(site, monkeypatch, (*ALL, SUBSET), "1")
    partial = TalosRepository.open(partial.root)
    report = deepen_http(partial, "origin", "main", None, client=site.client)
    assert _transferred(report) == len(missing - arrived)
    assert [row["id"] for row in partial.log(TRACKING)] == [tip, second, first]
    assert partial.collect_sync_inventory(tip) == source.collect_sync_inventory(tip)
    assert partial.read_snapshot_file(first, "wing.txt") == b"one\n"
    assert (partial.root / "notes.txt").read_bytes() == b"mine\n"
    partial.gc(prune_now=True, confirmed=True)
    assert held_keys(partial, keys) == keys
    _assert_released(partial)


@pytest.mark.parametrize("preflight", ["0", "1"])
def test_collection_after_page_acknowledgment_requires_fresh_upload(
    tmp_path, monkeypatch, preflight
):
    site = open_site(tmp_path, monkeypatch, preflight=preflight)
    source, first = publish_seed(tmp_path, site)
    target = _commit(source, {"new.bin": b"updated\n"}, "extra")
    fresh = inventory_keys(source, target) - inventory_keys(source, first)
    server = _server_state(site)

    def collect(request):
        if (request.method, request.url.path) == REFS:
            assert held_keys(site.repo, fresh) == fresh
            site.repo.gc()
            assert not held_keys(site.repo, fresh)

    site.calls.clear()
    site.client.event_hooks["request"].append(collect)
    with pytest.raises(RuntimeError, match=f"uncertain; observed {first}"):
        push_remote(source, s3_client=site.client)
    site.client.event_hooks["request"].remove(collect)
    assert site.count("write") == 3 and site.calls.count(REFS) == 1
    assert _server_state(site) == server
    assert source.get_ref(TRACKING) == first
    _assert_released(source)

    report = push_remote(source, s3_client=site.client)
    assert _transferred(report) == len(fresh)
    assert site.repo.get_ref(MAIN) == source.get_ref(TRACKING) == target
    assert _stored(site.repo) == _stored(source)
    assert receipts(site.repo)[2:] == [("remote_push", target), ("push", target)]
    assert site.repo.audit_verify()["valid"]
