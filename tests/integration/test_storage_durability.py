"""Storage failures stay typed, block publication and never reach clients with host paths."""

import os
import shlex
import struct
import sys

import pytest
from fastapi.testclient import TestClient
from talos_ci import TalosRepository
from talos_ci._native import StorageDurabilityError
from talos_ci.references import CONFIRM_BATCH
from talos_ci.remote.http import RemoteHttpError
from talos_ci.remote.protocol import blob_key
from talos_ci.remote.transfer import transfer_report, upload_inventory
from talos_ci.server import ServerSettings, create_app, mesh_merges
from talos_ci.server.workspaces import import_artifact_layout
from test_hosted_mesh_merge import WRITE, _make_app, _seed_conflict_repo
from test_mesh_publication import PREFIX, _pending
from test_polymesh_merge_cli import MESH_DIR

pytestmark = pytest.mark.skipif(
    not hasattr(os, "geteuid") or os.geteuid() == 0, reason="Needs enforced file permissions"
)


def _commit(repo, files, message="snapshot", **options):
    for name, data in files.items():
        (repo.root / name).write_bytes(data)
    repo.add(sorted(files), **options)
    return repo.commit(message)


def _seed(path, files=None):
    repo = TalosRepository.init(path)
    return repo, _commit(repo, files or {"a.txt": b"one\n", "b.bin": bytes(range(256)) * 200})


def _fail_confirmation(monkeypatch, storage_failure, kind=None, *, after=0):
    original = TalosRepository._confirm_raw_blobs
    calls = []

    def confirm(self, requested, hash_ids):
        hash_ids = list(hash_ids)
        if hash_ids and requested == (kind or requested):
            calls.append((requested, hash_ids))
            if len(calls) > after:
                raise storage_failure
        return original(self, requested, hash_ids)

    monkeypatch.setattr(TalosRepository, "_confirm_raw_blobs", confirm)
    return calls


def _server(tmp_path):
    app = create_app(ServerSettings(data_dir=tmp_path / "data", accounts_enabled=True))
    app.state.accounts.add_user("maintainer", "a safe password", admin=True)
    token = app.state.accounts.issue_token("maintainer", "sync")["token"]
    repo = TalosRepository.init(tmp_path / "data/repos/wing")
    client = TestClient(app, base_url="https://talos.test", raise_server_exceptions=False)
    client.headers.update({"Authorization": f"Bearer {token}", **WRITE})
    return client, repo


def _upload(client, source, revision):
    inventory = source.collect_sync_inventory(revision)
    for kind in ("chunk", "layout", "object"):
        for hash_id in inventory[kind + "s"]:
            response = _put(client, kind, hash_id, source.export_raw_blob(kind, hash_id))
            assert response.status_code == 204, response.text
    return inventory


def _put(client, kind, hash_id, data):
    return client.put(f"/v1/repos/wing/{kind}s/{hash_id}", content=data)


def _assert_sanitized(response, caplog, tmp_path):
    assert response.status_code == 500
    detail = response.json()["detail"]
    assert str(tmp_path) not in response.text and "store" not in detail.split("Reference")[1]
    reference = detail.rsplit(" ", 1)[1]
    assert any(reference in record.getMessage() for record in caplog.records)


def test_native_failure_keeps_its_type_and_context(storage_failure):
    assert isinstance(storage_failure, RuntimeError)
    assert storage_failure.phase in {"create_directory", "write_temp"}
    assert storage_failure.os_code == 13
    assert not storage_failure.installed and not storage_failure.recorded
    assert ".talos/store/objects" in storage_failure.path


def test_failed_add_preserves_staging_and_retries(tmp_path):
    repo, tip = _seed(tmp_path / "repo")
    (repo.root / "c.txt").write_text("three\n")
    before = repo.status()
    chunks = repo.root / ".talos/store/chunks"
    chunks.chmod(0o500)
    try:
        with pytest.raises(StorageDurabilityError):
            repo.add(["c.txt"])
    finally:
        chunks.chmod(0o700)
    assert repo.status() == before
    assert repo.get_ref("refs/heads/main") == tip
    repo.add(["c.txt"])
    assert repo.read_snapshot_file(repo.commit("retry"), "c.txt") == b"three\n"


def test_cli_reports_failure_without_a_success_line(tmp_path, cli):
    repo, tip = _seed(tmp_path / "repo")
    (repo.root / "c.txt").write_text("three\n")
    chunks = repo.root / ".talos/store/chunks"
    chunks.chmod(0o500)
    try:
        output = cli(repo.root, "add", "c.txt", error="c")
    finally:
        chunks.chmod(0o700)
    assert "Staged" not in output
    assert repo.get_ref("refs/heads/main") == tip
    cli(repo.root, "add", "c.txt")


def test_confirmation_is_bounded_and_rejects_bad_requests(tmp_path):
    repo, tip = _seed(tmp_path / "repo")
    inventory = repo.collect_sync_inventory(tip)
    for kind in ("chunk", "layout", "object"):
        repo._confirm_raw_blobs(kind, inventory[kind + "s"])
    repo._confirm_raw_blobs("object", [tip] * (CONFIRM_BATCH + 1))
    with pytest.raises(RuntimeError, match="at most"):
        repo._native._confirm_raw_blobs("object", [tip] * (CONFIRM_BATCH + 1))
    for kind, value in [("ref", tip), ("object", "../HEAD"), ("chunk", "0" * 64)]:
        with pytest.raises(RuntimeError) as caught:
            repo._confirm_raw_blobs(kind, [value])
        assert not isinstance(caught.value, StorageDurabilityError)


@pytest.mark.parametrize("kind", ["chunk", "layout", "object"])
def test_repeated_put_confirms_before_success(tmp_path, monkeypatch, caplog, storage_failure, kind):
    client, _ = _server(tmp_path)
    source, tip = _seed(tmp_path / "source")
    hash_id = source.collect_sync_inventory(tip)[kind + "s"][0]
    data = source.export_raw_blob(kind, hash_id)
    if kind == "layout":
        _upload(client, source, tip)
    assert _put(client, kind, hash_id, data).status_code == 204
    assert _put(client, kind, hash_id, data + b" ").status_code == 409
    assert _put(client, kind, "0" * 64, b"{}").status_code == 422
    with monkeypatch.context() as patch:
        calls = _fail_confirmation(patch, storage_failure, kind)
        _assert_sanitized(_put(client, kind, hash_id, data), caplog, tmp_path)
        assert calls == [(kind, [hash_id])]
    assert _put(client, kind, hash_id, data).status_code == 204


def test_put_reports_a_real_store_failure(tmp_path, caplog):
    client, repo = _server(tmp_path)
    source, tip = _seed(tmp_path / "source")
    chunk = source.collect_sync_inventory(tip)["chunks"][0]
    data = source.export_raw_blob("chunk", chunk)
    store = repo.root / ".talos/store/chunks"
    store.chmod(0o500)
    try:
        _assert_sanitized(_put(client, "chunk", chunk, data), caplog, tmp_path)
    finally:
        store.chmod(0o700)
    assert _put(client, "chunk", chunk, data).status_code == 204


@pytest.mark.parametrize("kind", ["chunk", "layout", "object"])
def test_reference_update_confirms_the_inventory_first(
    tmp_path, monkeypatch, caplog, storage_failure, kind
):
    monkeypatch.setenv("TALOS_PUBLICATION_PREFLIGHT", "0")
    client, repo = _server(tmp_path)
    source, first = _seed(tmp_path / "source")
    _upload(client, source, first)
    update = {"branch": "main", "expected_old": None, "new": first}
    assert client.put("/v1/repos/wing/refs", json=update).status_code == 200
    second = _commit(source, {"a.txt": b"two\n"}, "second")
    inventory = _upload(client, source, second)
    pushes = repo.reflog("main")
    update = {"branch": "main", "expected_old": first, "new": second}
    tag = {"name": "v1", "target": second, "annotation": None}
    with monkeypatch.context() as patch:
        calls = _fail_confirmation(patch, storage_failure, kind)
        for path, body in [("refs", update), ("tags", tag)]:
            _assert_sanitized(client.put(f"/v1/repos/wing/{path}", json=body), caplog, tmp_path)
    assert calls and set(calls[0][1]) <= set(inventory[kind + "s"])
    assert repo.get_ref("refs/heads/main") == first
    assert repo.reflog("main") == pushes
    assert not repo.tag_list()
    assert client.put("/v1/repos/wing/refs", json=update).status_code == 200
    assert client.put("/v1/repos/wing/tags", json=tag).status_code in {200, 201}
    assert repo.read_snapshot_file("main", "a.txt") == b"two\n"


def test_hosted_publication_confirms_chunks_deferred_by_an_existing_branch(
    tmp_path, monkeypatch, caplog, storage_failure
):
    monkeypatch.setenv("TALOS_PUBLICATION_PREFLIGHT", "0")
    client, repo = _server(tmp_path)
    source = TalosRepository.init(tmp_path / "source")
    tip = _commit(source, {"lazy.bin": b"deferred payload"}, lazy=True)
    remote = tmp_path / "remote"
    source.remote_add("origin", str(remote))
    source.push_local_remote("origin")
    repo.remote_add("origin", str(remote))
    repo.pull_local_remote("origin", lazy=True)
    chunk, = source.collect_sync_inventory(tip)["lazy_chunks"]
    assert repo.get_ref("refs/heads/main") == tip
    assert not repo.has_raw_blob("chunk", chunk)

    path = repo.root / ".talos/store/chunks" / chunk[:2] / chunk[2:4] / f"{chunk}.chk"
    path.parent.mkdir(parents=True)
    path.write_bytes(source.export_raw_blob("chunk", chunk))
    updates = [
        ("refs", {"branch": "copy", "expected_old": None, "new": tip}),
        ("tags", {"name": "v1", "target": tip, "annotation": None}),
    ]
    with monkeypatch.context() as patch:
        calls = _fail_confirmation(patch, storage_failure, "chunk")
        for endpoint, body in updates:
            response = client.put(f"/v1/repos/wing/{endpoint}", json=body)
            _assert_sanitized(response, caplog, tmp_path)
        assert calls == [("chunk", [chunk]), ("chunk", [chunk])]
    assert repo.get_ref("refs/heads/copy") is None
    assert not repo.tag_list()
    for endpoint, body in updates:
        assert client.put(f"/v1/repos/wing/{endpoint}", json=body).status_code == 200
    assert repo.read_snapshot_file("copy", "lazy.bin") == b"deferred payload"


@pytest.mark.parametrize("reply", ["lost", "malformed", "competing", "rejected"])
def test_ssh_publication_reply_does_not_acknowledge_an_uncertain_write(tmp_path, monkeypatch, reply):
    source, first = _seed(tmp_path / "source")
    branch = "topic"
    ref = f"refs/heads/{branch}"
    tracking = f"refs/remotes/origin/{branch}"
    remote = tmp_path / "remote"
    requests = tmp_path / "ssh-requests"
    helper = tmp_path / "ssh_helper.py"
    helper.write_text(
        """\
import json
import os
import sys
from talos_ci._native import serve_ssh

root = os.environ["TALOS_TEST_SSH_ROOT"]
payload = sys.stdin.buffer.read()
header = json.loads(payload.split(b"\\n", 1)[0])
with open(os.environ["TALOS_TEST_SSH_LOG"], "a") as log:
    print(header["op"], file=log)
mode = os.environ.get("TALOS_TEST_SSH_REPLY") if header["op"] == "publish" else None
if mode == "rejected":
    sys.exit("server could not sync the ref directory")
response = serve_ssh(root, payload)
if mode == "competing":
    header["target"], header["expected"] = header["expected"], header["target"]
    serve_ssh(root, json.dumps(header).encode() + b"\\n")
if mode == "malformed":
    print("incomplete reply")
    sys.exit(0)
if mode is not None:
    sys.exit(255)
sys.stdout.buffer.write(response)
"""
    )
    ssh = tmp_path / "ssh"
    ssh.write_text(f"#!/bin/sh\nexec {shlex.quote(sys.executable)} {shlex.quote(str(helper))}\n")
    ssh.chmod(0o700)
    monkeypatch.setenv("PATH", f"{tmp_path}{os.pathsep}{os.environ['PATH']}")
    monkeypatch.setenv("TALOS_TEST_SSH_ROOT", str(remote))
    monkeypatch.setenv("TALOS_TEST_SSH_LOG", str(requests))
    source.remote_add("origin", f"ssh://test{remote}")
    source.branch_create(branch)
    source.checkout(branch)
    source.push_local_remote("origin", branch=branch)
    target = _commit(source, {"a.txt": b"next\n"})

    monkeypatch.setenv("TALOS_TEST_SSH_REPLY", reply)
    with pytest.raises(RuntimeError) as caught:
        source.push_local_remote("origin", branch=branch, expected_lease=first)
    assert source.get_ref(tracking) == first
    log = requests.read_text().splitlines()
    observed = target if reply in {"lost", "malformed"} else first
    assert (remote / ref).read_text().strip() == observed
    if reply == "rejected":
        assert "server could not sync the ref directory" in str(caught.value)
        assert log[-1] == "publish"
        return
    assert log[-2:] == ["publish", "get_ref"]
    assert f"observed {ref} at {observed}" in str(caught.value)

    if reply == "lost":
        monkeypatch.delenv("TALOS_TEST_SSH_REPLY")
        with pytest.raises(RuntimeError, match="stale lease"):
            source.push_local_remote("origin", branch=branch, expected_lease=first)
        source.push_local_remote("origin", branch=branch, expected_lease=observed)
        assert source.get_ref(tracking) == target
        assert len(list((remote / ".talos-sync/recovery").iterdir())) == 1


class _Backend:
    def __init__(self, error=None, winner=None):
        self.error, self.winner, self.blobs = error, winner, {}

    def exists(self, key):
        return key in self.blobs

    def get(self, key):
        return self.blobs[key]

    def put(self, key, data):
        self.blobs[key] = data
        if key.startswith("layouts/") and self.error is not None:
            self.blobs[key] = self.winner or data
            raise self.error


@pytest.mark.parametrize(
    "error",
    [
        RuntimeError("Could not reach Talos server: timed out"),
        RemoteHttpError(500, "storage failed"),
        RemoteHttpError(422, "Invalid CAS blob."),
        TimeoutError("timed out"),
    ],
)
def test_layout_upload_failure_is_not_masked_by_a_visible_key(tmp_path, error):
    repo, tip = _seed(tmp_path / "repo", {"a.txt": b"one\n"})
    backend = _Backend(error)
    with pytest.raises(type(error)) as caught:
        report = transfer_report("push", "origin", "main", tip)
        upload_inventory(repo, backend, repo.collect_sync_inventory(tip), report)
    assert caught.value is error
    assert any(key.startswith("layouts/") for key in backend.blobs)
    assert not any(key.startswith("objects/") for key in backend.blobs)


def _alternate_layouts(tmp_path):
    triangles = [
        struct.pack("<12fH", 0, 0, 1, x, y, 0, x + 1, y, 0, x, y + 1, 0, 0)
        for x in range(40)
        for y in range(40)
    ]
    wing = bytes(80) + struct.pack("<I", len(triangles)) + b"".join(triangles)
    plain = TalosRepository.init(tmp_path / "plain")
    meshed = TalosRepository.init(tmp_path / "meshed")
    tips = [
        _commit(plain, {"wing.stl": wing}, force_raw_cdc=True),
        _commit(meshed, {"wing.stl": wing}),
    ]
    contents = [
        repo.collect_sync_inventory(tip)["layouts"][0]
        for repo, tip in zip([plain, meshed], tips, strict=True)
    ]
    assert contents[0] == contents[1]
    layouts = [repo.export_raw_blob("layout", contents[0]) for repo in (plain, meshed)]
    assert layouts[0] != layouts[1]
    return plain, meshed, tips, contents[0], wing


def test_layout_conflict_accepts_only_a_complete_winner(tmp_path):
    plain, meshed, (_, tip), content, _ = _alternate_layouts(tmp_path)
    winner = plain.export_raw_blob("layout", content)
    inventory = meshed.collect_sync_inventory(tip)
    report = transfer_report("push", "origin", "main", tip)
    backend = _Backend(RemoteHttpError(409, "exists"), winner)
    with pytest.raises(RuntimeError, match="is missing chunk"):
        upload_inventory(meshed, backend, inventory, report)
    backend = _Backend(RemoteHttpError(409, "exists"), winner)
    for chunk in plain.collect_sync_inventory("HEAD")["chunks"]:
        backend.blobs[blob_key("chunk", chunk)] = plain.export_raw_blob("chunk", chunk)
    report = transfer_report("push", "origin", "main", tip)
    upload_inventory(meshed, backend, inventory, report)
    assert report["layouts_skipped"] == 1


@pytest.mark.parametrize("kind", ["object", "layout", "chunk"])
def test_scratch_import_confirms_the_layout_selected_by_the_source(
    tmp_path, monkeypatch, storage_failure, kind
):
    source, scratch, (tip, _), content, wing = _alternate_layouts(tmp_path)
    artifact = scratch.snapshot_tree("HEAD")["entries"][0]["artifact_id"]
    source.import_raw_blob("object", artifact, scratch.export_raw_blob("object", artifact))
    selected = source.export_raw_blob("layout", content)
    expected = {
        "object": {artifact},
        "layout": {content},
        "chunk": set(source.collect_sync_inventory(tip)["chunks"]),
    }
    with monkeypatch.context() as patch:
        calls = _fail_confirmation(patch, storage_failure, kind)
        with pytest.raises(StorageDurabilityError):
            import_artifact_layout(source, scratch, artifact)
    assert set(calls[0][1]) == expected[kind]
    import_artifact_layout(source, scratch, artifact)
    assert source.export_raw_blob("layout", content) == selected
    assert source.read_snapshot_file(tip, "wing.stl") == wing


def test_mesh_publication_failure_keeps_the_review_and_publishes_once(
    tmp_path, monkeypatch, caplog, storage_failure
):
    repo, _, _ = _seed_conflict_repo(tmp_path / "repos/aero")
    tip = repo.resolve_rev("main")
    expected = repo.read_snapshot_file("feat", f"{MESH_DIR}/points")
    app = _make_app(tmp_path, seed_users=True)
    with TestClient(app, base_url="https://talos.test", raise_server_exceptions=False) as client:
        params = _pending(client, "default")
        location = mesh_merges.merge_root(repo, "main")

        def complete():
            return client.put(PREFIX + "/merge", params=params, headers=WRITE)

        with monkeypatch.context() as patch:
            _fail_confirmation(patch, storage_failure, "chunk")
            _assert_sanitized(complete(), caplog, tmp_path)
        prepared = mesh_merges.read_merge_state(location)["prepared_snapshot"]
        assert prepared and repo.resolve_rev("main") == tip
        assert client.get(PREFIX + "/merge", params={"branch": "main"}).json()["pending"]

        write_state = mesh_merges.write_merge_state

        def lose_receipt(target, state):
            if state.get("published_snapshot"):
                raise storage_failure
            write_state(target, state)

        with monkeypatch.context() as patch:
            patch.setattr(mesh_merges, "write_merge_state", lose_receipt)
            _assert_sanitized(complete(), caplog, tmp_path)
        assert repo.resolve_rev("main") == prepared
        assert location.is_dir()
        finished = complete()
        assert finished.status_code == 200, finished.text
        assert finished.json()["published_snapshot"] == prepared
    assert repo.resolve_rev("main") == prepared
    assert not location.exists()
    assert repo.read_snapshot_file("main", f"{MESH_DIR}/points") == expected
    published = [row for row in repo.reflog("main") if row["new_snapshot"] == prepared]
    assert len(published) == 1


def test_merge_state_replacement_failure_keeps_the_previous_state(tmp_path):
    repo, _ = _seed(tmp_path / "repo")
    location = mesh_merges.merge_root(repo, "main")
    mesh_merges.write_merge_state(location, {"generation": 1})
    location.chmod(0o500)
    try:
        with pytest.raises(StorageDurabilityError):
            mesh_merges.write_merge_state(location, {"generation": 2})
    finally:
        location.chmod(0o700)
    assert mesh_merges.read_merge_state(location) == {"generation": 1}
    mesh_merges.write_merge_state(location, {"generation": 2})
    assert mesh_merges.read_merge_state(location) == {"generation": 2}
    assert [path.name for path in location.iterdir()] == ["state.json"]
