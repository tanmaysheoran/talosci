import httpx
import pytest
from fastapi.testclient import TestClient
from talos_ci import TalosRepository
from talos_ci.remote import push_remote
from talos_ci.remote.http import HttpRemoteBackend, RemoteHttpError, save_credential
from talos_ci.remote.negotiation import PROBE, READ, WRITE
from test_transfer_tls import hosted

ALL = (PROBE, READ, WRITE)
URL = "https://testserver/wing"
TRACKING = "refs/remotes/origin/main"


def _source(path):
    repo = TalosRepository.init(path)
    repo.remote_add("origin", URL)
    (path / "a").write_text("origin\n")
    repo.add(["a"])
    return repo, repo.commit("publish")


def _client(path, monkeypatch, capabilities=ALL):
    monkeypatch.setenv("TALOS_CONFIG_DIR", str(path / "config"))
    monkeypatch.setenv("TALOS_TRANSFER_MODE", "batch")
    app, token, host = hosted(path / "host", capabilities)
    save_credential(URL, token)
    client = TestClient(app, base_url="https://testserver")
    calls = []
    client.event_hooks["request"].append(lambda req: calls.append((req.method, req.url.path)))
    return client, host, calls


@pytest.mark.parametrize("capabilities", [(), (PROBE,), (READ, PROBE), (WRITE,)])
def test_modes_before_first_write(tmp_path, monkeypatch, capabilities):
    client, host, calls = _client(tmp_path, monkeypatch, capabilities)
    source, tip = _source(tmp_path / "src")
    for mode in ("wrong", "batch"):
        monkeypatch.setenv("TALOS_TRANSFER_MODE", mode)
        with pytest.raises((ValueError, RuntimeError), match="TALOS_TRANSFER_MODE|batch"):
            push_remote(source, s3_client=client)
        assert all(verb == "GET" for verb, _ in calls)
        assert host.get_ref("refs/heads/main") is None
    monkeypatch.setenv("TALOS_TRANSFER_MODE", "auto")
    push_remote(source, s3_client=client)
    assert not any("/transfer/" in path for _, path in calls)
    assert source.get_ref(TRACKING) == host.get_ref("refs/heads/main") == tip


@pytest.mark.parametrize(
    "event",
    ["timeout", "lost_and_unreadable", "server", "wrong", "late_error", "redirect", "tracking"],
)
def test_confirmed_or_uncertain_publication_is_never_replayed(tmp_path, monkeypatch, event):
    client, host, calls = _client(tmp_path, monkeypatch)
    source, tip = _source(tmp_path / "src")
    if event == "tracking":
        monkeypatch.setattr(source, "record_remote_ref", lambda *args: False)
        match = "published.*tracking"
    else:
        match = "uncertain.*" + ("could not read" if event == "lost_and_unreadable" else tip)

        def drop(response):
            if not response.request.url.path.endswith("/refs"):
                return
            if response.request.method == "PUT":
                assert response.status_code == 200
                if event == "wrong":
                    response.read()
                    response._content = b'{"target": "wrong"}'
                    return
                if event == "redirect":
                    response.status_code = 307
                    response.headers["Location"] = "/different"
                    return
                if event in ("server", "late_error"):
                    response.status_code = 502 if event == "server" else 422
                    return
                raise httpx.ReadTimeout("lost response")
            if event == "lost_and_unreadable" and ("PUT", response.request.url.path) in calls:
                raise httpx.ReadTimeout("lost readback")

        client.event_hooks["response"].append(drop)
    with pytest.raises(RuntimeError, match=match):
        push_remote(source, s3_client=client)
    assert host.get_ref("refs/heads/main") == tip
    assert source.get_ref(TRACKING) is None
    assert host.audit_verify()["valid"]
    assert [path for method, path in calls if method == "PUT"] == ["/v1/repos/wing/refs"]
    assert calls.count(("GET", "/v1/repos/wing/refs")) == (1 if event == "tracking" else 2)


def test_lease_is_rechecked_after_upload(tmp_path, monkeypatch):
    client, host, calls = _client(tmp_path, monkeypatch)
    source, first = _source(tmp_path / "src")
    source.branch_create("topic")
    push_remote(source, branch="topic", s3_client=client)
    (source.root / "a").write_text("competing\n")
    source.add(["a"])
    competitor = source.commit("competing")
    push_remote(source, s3_client=client)
    source.checkout("topic")
    (source.root / "a").write_text("candidate\n")
    source.add(["a"])
    source.commit("candidate")
    calls.clear()
    original = HttpRemoteBackend.publish_ref

    def race(backend, ref_name, observed, target, *, force):
        assert force
        assert host.compare_and_swap_branch("topic", first, competitor)
        original(backend, ref_name, observed, target, force=force)

    monkeypatch.setattr(HttpRemoteBackend, "publish_ref", race)
    with pytest.raises(RemoteHttpError, match="409"):
        push_remote(source, branch="topic", force_with_lease=True, s3_client=client)
    assert host.get_ref("refs/heads/topic") == competitor
    assert source.get_ref("refs/remotes/origin/topic") == first
    assert calls.count(("PUT", "/v1/repos/wing/refs")) == 1
    assert host.audit_verify()["valid"]


def test_inventory_rejects_conflicting_artifact_sizes(tmp_path):
    import json

    from talos_ci import blake3_hex

    repo, tip = _source(tmp_path / "src")

    def store(obj):
        raw = json.dumps(obj, separators=(",", ":")).encode()
        key = blake3_hex(raw)
        repo.import_raw_blob("object", key, raw)
        return key

    snap = json.loads(repo.export_raw_blob("object", tip))
    tree = json.loads(repo.export_raw_blob("object", snap["tree_id"]))
    entry = next(e for e in tree["entries"] if e["path"] == "a")
    artifact = json.loads(repo.export_raw_blob("object", entry["artifact_id"]))
    artifact["size_bytes"] += 1
    tree["entries"].append(dict(entry, path="z", artifact_id=store(artifact)))
    snap["tree_id"] = store(tree)
    malformed = store(snap)
    with pytest.raises(RuntimeError, match="layout size"):
        repo.collect_sync_inventory(malformed)


def test_lock_rechecked_after_immutable_transfer(tmp_path, monkeypatch):
    client, host, calls = _client(tmp_path, monkeypatch)
    source, tip = _source(tmp_path / "src")
    push_remote(source, s3_client=client)
    (source.root / "a").write_text("changed")
    source.add(["a"])
    candidate = source.commit("other")
    calls.clear()

    def lock_before_ref(request):
        if request.method == "PUT" and request.url.path.endswith("/refs"):
            host.lock("a", owner="other")

    client.event_hooks["request"].append(lock_before_ref)
    with pytest.raises(RemoteHttpError, match="423|409"):
        push_remote(source, s3_client=client)
    assert host.has_raw_blob("object", candidate)
    assert host.get_ref("refs/heads/main") == source.get_ref(TRACKING) == tip
    assert host.audit_verify()["valid"]


def test_tag_publication_acknowledgment_is_not_retried(tmp_path, monkeypatch):
    client, host, calls = _client(tmp_path, monkeypatch)
    source, tip = _source(tmp_path / "src")
    source.tag_create("v1")

    def drop(response):
        if response.request.method == "PUT" and response.request.url.path.endswith("/tags"):
            assert response.status_code == 200
            raise httpx.ReadTimeout("lost acknowledgment")

    client.event_hooks["response"].append(drop)
    with pytest.raises(RuntimeError, match=f"uncertain.*{tip}"):
        push_remote(source, tags=True, s3_client=client)
    assert host.tag_list() == source.tag_list()
    assert calls.count(("PUT", "/v1/repos/wing/tags")) == 1
    assert calls.count(("GET", "/v1/repos/wing/tags")) == 1
    assert host.get_ref("refs/heads/main") is None
    assert host.audit_verify()["valid"]


@pytest.mark.parametrize("status", [408, 502, 503, 504])
def test_gateway_error_probes_and_stops_after_first_page(tmp_path, monkeypatch, status):
    from talos_ci.remote.batch_http import WriteUncertain

    client, host, calls = _client(tmp_path, monkeypatch)
    repo, _ = _source(tmp_path / "upload")

    def fail(response):
        if response.request.url.path.endswith("/transfer/write"):
            assert response.is_success
            response.status_code = status

    client.event_hooks["response"].append(fail)
    with pytest.raises(WriteUncertain, match="1 of 1 items present"):
        push_remote(repo, s3_client=client)
    paths = [path.split("/")[-1] for method, path in calls if method == "POST"]
    assert paths.count("write") == 1
    assert paths[-2:] == ["write", "probe"]
    assert host.get_ref("refs/heads/main") is repo.get_ref(TRACKING) is None


def test_shared_digest_is_tracked_separately_for_each_blob_kind(tmp_path, monkeypatch):
    client, host, _ = _client(tmp_path, monkeypatch)
    source, first = _source(tmp_path / "src")
    push_remote(source, s3_client=client)
    raw = source.export_raw_blob("object", first)
    (source.root / "copy").write_bytes(raw)
    source.add(["copy"])
    next_tip = source.commit("original object as content")
    inventory = source.collect_sync_inventory(next_tip)
    assert all(first in inventory[kind] for kind in ("chunks", "objects", "layouts"))
    result = push_remote(source, s3_client=client)
    assert result["chunks_transferred"] == result["layouts_transferred"] == 1
    assert host.read_snapshot_file(next_tip, "copy") == host.export_raw_blob("object", first)
    for kind in ("chunk", "object", "layout"):
        assert host.export_raw_blob(kind, first) == source.export_raw_blob(kind, first)


def test_presence_is_insufficient_for_publication(tmp_path, monkeypatch):
    from talos_ci.remote.batch_http import BatchHttp

    client, host, calls = _client(tmp_path, monkeypatch)
    source, _ = _source(tmp_path / "src")
    probe = BatchHttp.probe

    def incomplete(self, keys):
        return [
            key.kind == "chunk" or item for key, item in zip(keys, probe(self, keys), strict=True)
        ]

    monkeypatch.setattr(BatchHttp, "probe", incomplete)
    with pytest.raises(RuntimeError):
        push_remote(source, s3_client=client)
    assert calls.count(("PUT", "/v1/repos/wing/refs")) == 1
    assert host.get_ref("refs/heads/main") is source.get_ref(TRACKING) is None
    assert host.audit_verify()["valid"]


def test_initial_stale_lease_stops_before_immutable_upload(tmp_path, monkeypatch):
    client, host, calls = _client(tmp_path, monkeypatch)
    source, tip = _source(tmp_path / "src")
    source.branch_create("topic")
    push_remote(source, branch="topic", s3_client=client)
    calls.clear()
    with pytest.raises(RuntimeError, match="Stale lease"):
        push_remote(source, branch="topic", force_with_lease="topic:" + "1" * 64, s3_client=client)
    assert all(method == "GET" for method, _ in calls)
    assert host.get_ref("refs/heads/topic") == tip
