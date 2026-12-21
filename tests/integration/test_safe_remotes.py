"""Regression coverage for remote publication and workspace isolation."""

import hashlib
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager
from pathlib import Path
from threading import Barrier, Lock
from xml.etree.ElementTree import Element, SubElement, tostring

import httpx
import pytest
from talos_ci import TalosRepository
from talos_ci.remote import S3SigV4Backend, clone_remote, fetch_remote, pull_remote, push_remote


class MemoryS3:
    def __init__(self, conditional=True):
        self.conditional = conditional
        self.objects = {}
        self.writes = []
        self.lock = Lock()
        self.client = httpx.Client(transport=httpx.MockTransport(self.request))

    def request(self, request):
        key = request.url.path.strip("/")
        with self.lock:
            old = self.objects.get(key)
            etag = f'"{hashlib.sha256(old).hexdigest()}"' if old is not None else None
            if request.method == "PUT":
                self.writes.append((key, dict(request.headers)))
                if self.conditional:
                    if request.headers.get("if-none-match") == "*" and old is not None:
                        return httpx.Response(412)
                    if "if-match" in request.headers and request.headers["if-match"] != etag:
                        return httpx.Response(412)
                self.objects[key] = request.content
                return httpx.Response(200)
            if request.url.params.get("list-type") == "2":
                result = Element("ListBucketResult")
                prefix = key + "/" + request.url.params["prefix"]
                for stored_key in sorted(self.objects):
                    if stored_key.startswith(prefix):
                        SubElement(SubElement(result, "Contents"), "Key").text = stored_key.split(
                            "/", 1
                        )[1]
                return httpx.Response(200, content=tostring(result))
            if old is None:
                return httpx.Response(404)
            return httpx.Response(200, content=old, headers={"ETag": etag})


def commit(repo, value, name="tracked.txt", *, lazy=False):
    (repo.root / name).write_text(value)
    repo.add([name], lazy=lazy)
    return repo.commit(value)


@pytest.fixture(params=["file", "s3"])
def configured(request, tmp_path):
    seed = TalosRepository.init(tmp_path / "seed")
    if request.param == "s3":
        store = MemoryS3()
        url = "s3://bucket/project"
        client = store.client
        endpoint = "https://object-store.test"
    else:
        store = None
        url = (tmp_path / "storage").as_uri()
        client = endpoint = None
    seed.remote_add("origin", url, endpoint=endpoint)

    def push(repo=seed, **options):
        return push_remote(repo, s3_client=client, **options)

    def clone(name, **options):
        return clone_remote(url, tmp_path / name, endpoint=endpoint, s3_client=client, **options)[0]

    return seed, store, client, push, clone


def test_fetch_and_failed_pull_preserve_workspace_and_stage(configured):
    seed, _, client, push, clone = configured
    old = commit(seed, "base")
    push()
    peer = clone("peer")
    (peer.root / "tracked.txt").write_text("staged edit")
    peer.add(["tracked.txt"])
    (peer.root / "tracked.txt").write_text("unstaged edit")
    before = peer.status()
    target = commit(seed, "remote update")
    push()

    result = fetch_remote(peer, s3_client=client)
    assert result["reports"][0]["snapshot_id"] == target
    assert peer.get_ref("refs/remotes/origin/main") == target
    assert peer.get_ref("refs/heads/main") == old
    assert peer.status() == before
    assert (peer.root / "tracked.txt").read_text() == "unstaged edit"
    with pytest.raises(RuntimeError, match="uncommitted"):
        pull_remote(peer, s3_client=client)
    assert peer.get_ref("refs/heads/main") == old

    commit(seed, "incoming", "local-only.txt")
    push()
    (peer.root / "local-only.txt").write_text("keep me")
    with pytest.raises(RuntimeError, match="untracked"):
        pull_remote(peer, force=True, s3_client=client)
    assert (peer.root / "local-only.txt").read_text() == "keep me"
    assert (peer.root / "tracked.txt").read_text() == "unstaged edit"
    assert peer.get_ref("refs/heads/main") == old


def test_divergent_push_requires_fresh_lease(configured):
    seed, store, client, push, clone = configured
    base = commit(seed, "base")
    push()
    seed.branch_create("experiment")
    seed.checkout("experiment")
    push()
    peer = clone("peer", branch="experiment")
    original = commit(seed, "remote experiment")
    push()
    replacement = commit(peer, "local experiment")

    with pytest.raises(RuntimeError, match="history absent"):
        push(peer)
    with pytest.raises(RuntimeError, match="[Ss]tale lease"):
        push(peer, force_with_lease=f"experiment:{base}")
    fetch_remote(peer, branch="experiment", s3_client=client)
    assert push(peer, force_with_lease=True)["snapshot_id"] == replacement
    assert (
        fetch_remote(seed, branch="experiment", s3_client=client)["reports"][0]["snapshot_id"]
        == replacement
    )

    if store is not None:
        records = [value for key, value in store.objects.items() if "/.talos-sync/recovery/" in key]
        assert len(records) == 1 and original.encode() in records[0]
    else:
        remote = Path(seed.remote_list()["origin"]["url"].removeprefix("file://"))
        (record,) = (remote / ".talos-sync" / "recovery").iterdir()
        assert original in record.read_text()
    with pytest.raises(RuntimeError, match="protected"):
        push(peer, branch="main", force_with_lease=True)


def test_lazy_push_uses_remote_chunks_and_fails_if_dependency_is_unavailable(
    configured, monkeypatch
):
    seed, store, client, push, clone = configured
    commit(seed, "heavy contents", "mesh.txt", lazy=True)
    push()
    peer = clone("peer", lazy=True)
    assert not (peer.root / "mesh.txt").exists()
    peer.branch_create("peer")
    peer.checkout("peer", lazy=True)

    needed = peer.collect_sync_inventory("peer")["lazy_chunks"]
    assert len(needed) == 1
    (chunk,) = needed
    assert not peer.has_raw_blob("chunk", chunk)
    assert push(peer)["chunks_skipped"] == 1

    if store is not None:
        from talos_ci.remote.hydrate import open_backend

        @contextmanager
        def with_mock(spec, _client):
            with open_backend(spec, client) as backend:
                yield backend

        monkeypatch.setattr("talos_ci.remote.hydrate.open_backend", with_mock)
        hydrated = clone("hydrated", lazy=True)
        assert hydrated.hydrate() == ["mesh.txt"]
        assert (hydrated.root / "mesh.txt").read_text() == "heavy contents"
        del store.objects[f"bucket/project/chunks/{chunk[:2]}/{chunk}"]
    else:
        remote = Path(seed.remote_list()["origin"]["url"].removeprefix("file://"))
        (remote / "chunks" / chunk[:2] / chunk).unlink()
    peer.branch_create("missing")
    with pytest.raises(RuntimeError, match="unavailable locally and on the remote"):
        push(peer, branch="missing")


def test_annotated_tag_metadata_survives_transport(configured):
    seed, _, client, push, clone = configured
    old = commit(seed, "base")
    push()
    peer = clone("peer")
    seed.tag_create("baseline", old, message="Validated flap geometry")
    assert len(push(tags=True)["tags"]) == 1
    report = fetch_remote(peer, tags=True, s3_client=client)
    assert len(report["tags"]) == 1
    assert peer.tag_list() == seed.tag_list()
    peer.tag_delete("baseline")
    peer.tag_create("baseline", old, message="Different description")
    with pytest.raises(RuntimeError, match="already exists"):
        push(peer, tags=True)
    assert len(push(tags=True)["tags"]) == 1


def test_s3_preconditions_are_bound_to_observation_and_enforced():
    store = MemoryS3()
    backend = S3SigV4Backend("s3://bucket/project", endpoint="https://s3.test", client=store.client)
    backend.ensure_conditional_writes()
    name = "refs/heads/experiment"
    base, first, second = (character * 64 for character in "abc")
    backend.publish_ref(name, backend.observe_ref(name), base)
    barrier = Barrier(2)

    def publish(target):
        observed = backend.observe_ref(name)
        barrier.wait()
        try:
            backend.publish_ref(name, observed, target)
        except RuntimeError as exc:
            assert "changed during push" in str(exc)
            return None
        return target

    with ThreadPoolExecutor(2) as executor:
        winners = [tip for tip in executor.map(publish, [first, second]) if tip]
    assert winners == [backend.get_ref(name)]
    ref_writes = [headers for key, headers in store.writes if key.endswith(name)]
    assert ref_writes[0]["if-none-match"] == "*"
    assert ref_writes[1]["if-match"] == ref_writes[2]["if-match"]
    assert "SignedHeaders=host;if-match;" in ref_writes[1]["authorization"]


def test_s3_endpoint_that_ignores_conditions_cannot_publish(tmp_path):
    store = MemoryS3(conditional=False)
    repo = TalosRepository.init(tmp_path / "repo")
    repo.remote_add("origin", "s3://bucket", endpoint="https://s3.test")
    commit(repo, "base")
    with pytest.raises(RuntimeError, match="did not enforce conditional writes"):
        push_remote(repo, s3_client=store.client)
    assert not any("/refs/" in key for key in store.objects)


def test_hosted_lease_checks_protection_and_preserves_reflog(tmp_path, monkeypatch):
    import asyncio

    from talos_ci.server import ServerSettings, create_app

    data = tmp_path / "data"
    app = create_app(ServerSettings(data_dir=data, accounts_enabled=True))
    app.state.accounts.add_user("maintainer", "a safe password", admin=True)
    token = app.state.accounts.issue_token("maintainer", "sync")["token"]
    monkeypatch.setattr("talos_ci.remote.http.credentials", lambda: {"https://talos.test": token})
    server = TalosRepository.init(data / "repos" / "project")

    class AsgiClient:
        def request(self, method, url, **kwargs):
            async def run():
                transport = httpx.ASGITransport(app=app)
                async with httpx.AsyncClient(transport=transport) as client:
                    return await client.request(method, url, **kwargs)

            return asyncio.run(run())

    client = AsgiClient()
    url = "https://talos.test/project"
    seed = TalosRepository.init(tmp_path / "seed")
    old = commit(seed, "base")
    push_remote(seed, url, s3_client=client)
    seed.branch_create("experiment")
    seed.checkout("experiment")
    push_remote(seed, url, s3_client=client)
    peer, _ = clone_remote(url, tmp_path / "peer", branch="experiment", s3_client=client)

    displaced = commit(seed, "displaced")
    push_remote(seed, url, s3_client=client)
    replacement = commit(peer, "replacement")
    with pytest.raises(RuntimeError, match="Stale lease"):
        push_remote(peer, s3_client=client, force_with_lease=True)
    fetch_remote(peer, branch="experiment", s3_client=client)
    push_remote(peer, s3_client=client, force_with_lease=True)

    assert server.get_ref("refs/heads/experiment") == replacement
    assert any(
        entry["old_snapshot"] == displaced
        and entry["new_snapshot"] == replacement
        and entry["actor"] == "maintainer"
        and entry["operation"] == "remote_force_with_lease"
        for entry in server.reflog("experiment")
    )
    protected = client.request(
        "PUT",
        url.replace("/project", "/v1/repos/project/refs"),
        headers={"Authorization": f"Bearer {token}"},
        json={"branch": "main", "expected_old": old, "new": replacement, "force_with_lease": True},
    )
    assert protected.status_code == 403
    assert server.get_ref("refs/heads/main") == old

    peer.tag_create("baseline", old, message="Approved geometry")
    push_remote(peer, s3_client=client, tags=True)
    assert server.tag_list() == peer.tag_list()


def test_different_upstream_branch_names(configured):
    seed, _, client, push, clone = configured
    first = commit(seed, "first")
    push()
    peer = clone("peer")
    peer.branch_create("local")
    peer.checkout("local")
    peer.branch_set_upstream("local", "origin", "main")
    second = commit(seed, "second")
    push()
    pull_remote(peer, s3_client=client)
    assert peer.resolve_rev("local") == second
    assert peer.resolve_rev("main") == first
    third = commit(peer, "third")
    push(peer)
    fetch_remote(seed, s3_client=client)
    assert seed.resolve_rev("origin/main") == third
    assert "local" not in seed.remote_tracking_refs("origin")
    with pytest.raises(RuntimeError, match="protected"):
        push(peer, force_with_lease=True)


def test_fetch_all_prune_and_capability_rejection(tmp_path, monkeypatch):
    r1, r2 = tmp_path / "r1", tmp_path / "r2"
    seed = TalosRepository.init(tmp_path / "seed")
    for name, path in (("origin", r1), ("mirror", r2)):
        seed.remote_add(name, str(path))
    commit(seed, "base")
    for name in ("origin", "mirror"):
        push_remote(seed, name)
    seed.branch_create("temp")
    seed.checkout("temp")
    commit(seed, "temp-tip")
    push_remote(seed, "origin", branch="temp")
    peer, _ = clone_remote(str(r1), tmp_path / "peer")
    peer.remote_add("mirror", str(r2))
    assert len(fetch_remote(peer, all_remotes=True)["reports"]) >= 2
    (r1 / "refs" / "heads" / "temp").unlink()
    assert "origin/temp" in fetch_remote(peer, "origin", prune=True)["pruned"]
    assert peer.get_ref("refs/remotes/origin/temp") is None
    monkeypatch.setattr("talos_ci.remote.http.credentials", lambda: {"https://old.test": "tok"})
    old = type("Old", (), {"request": lambda *_a, **_k: httpx.Response(200, json={"default_branch": "main", "capabilities": []})})()
    peer.branch_create("feat")
    peer.checkout("feat")
    with pytest.raises(RuntimeError, match="force-with-lease"):
        push_remote(peer, "https://old.test/repo", branch="feat", s3_client=old, force_with_lease=f"feat:{'a'*64}")
    with pytest.raises(RuntimeError, match="tag"):
        push_remote(peer, "https://old.test/repo", s3_client=old, tags=True)
