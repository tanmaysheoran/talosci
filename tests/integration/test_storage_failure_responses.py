"""Every hosted write reports a storage failure as itself, not as a rejected request."""

import sys
from types import SimpleNamespace

import pytest
from fastapi.testclient import TestClient
from talos_ci import StorageDurabilityError, TalosRepository
from talos_ci.remote import hydrate
from talos_ci.remote.protocol import blob_key
from talos_ci.remote.transfer import download_revision, transfer_report
from talos_ci.server import ServerSettings, create_app
from talos_ci.server.run_store import RunStore
from test_hosted_mesh_merge import WRITE, _login, _make_app, _mesh_zip, _seed_conflict_repo
from test_mesh_publication import PREFIX
from test_polymesh_merge_cli import MESH_DIR
from test_storage_durability import _assert_sanitized, _seed, _server

WING = "/api/repos/wing"


def _raising(failure):
    def refuse(*_args, **_kwargs):
        raise failure

    return refuse


def _edit(tip):
    changes = [{"path": "a.txt", "text": "two\n"}]
    return {"branch": "main", "parent": tip, "message": "edit", "changes": changes}


@pytest.mark.parametrize(
    ("method", "verb", "path", "body"),
    [
        ("compare_and_swap_branch", "post", "/branches", {"name": "next"}),
        ("branch_delete", "delete", "/branches?name=side&force=true", None),
        ("branch_rename", "post", "/branches/rename", {"old": "side", "new": "other"}),
        ("tag_create", "post", "/tags", {"name": "v2"}),
        ("tag_delete", "delete", "/tags?name=v1", None),
        ("lock", "post", "/locks", {"path": "b.bin"}),
        ("unlock", "delete", "/locks?path=a.txt", None),
        ("commit", "post", "/commits", _edit),
        ("get_snapshot", "post", "/merge", {"branch": "main", "source": "side"}),
        ("merge_v2", "post", "/merge", {"branch": "main", "source": "side"}),
        ("open", "get", "/tags", None),
    ],
)
def test_reference_and_content_writes(
    tmp_path, monkeypatch, caplog, storage_failure, method, verb, path, body
):
    client, repo = _server(tmp_path)
    (repo.root / "a.txt").write_text("one\n")
    (repo.root / "b.bin").write_bytes(b"\0\1")
    repo.add(["a.txt", "b.bin"])
    tip = repo.commit("base")
    repo.branch_create("side")
    repo.checkout("side")
    (repo.root / "side.txt").write_text("side\n")
    repo.add(["side.txt"])
    repo.commit("side")
    repo.checkout("main")
    repo.tag_create("v1")
    repo.lock("a.txt", owner="maintainer")
    before = repo.branches(), repo.tag_list(), repo.status()["locks"], repo.reflog("main")
    if callable(body):
        body = body(tip)
    options = {} if body is None else {"json": body}
    with monkeypatch.context() as patch:
        patch.setattr(TalosRepository, method, _raising(storage_failure))
        response = client.request(verb, WING + path, **options)
        _assert_sanitized(response, caplog, tmp_path)
    after = repo.branches(), repo.tag_list(), repo.status()["locks"], repo.reflog("main")
    assert after == before
    retried = client.request(verb, WING + path, **options)
    assert retried.is_success, retried.text


def _review(client, tmp_path, action, pending):
    version = {
        "branch": "main",
        "operation_id": pending["operation_id"],
        "expected_generation": pending["generation"],
    }
    choice = {**version, "path": MESH_DIR, "side": "theirs"}
    if action == "region":
        choice["region"] = "region"
        return client.post(PREFIX + "/resolve", json=choice, headers=WRITE)
    if action == "group":
        choice["whole_mesh"] = True
        return client.post(PREFIX + "/resolve", json=choice, headers=WRITE)
    if action == "file":
        return client.post(PREFIX + "/resolve", json=choice, headers=WRITE)
    if action == "accept":
        approval = {**version, "candidate_id": "0" * 16}
        return client.post(PREFIX + "/merge/accept", json=approval, headers=WRITE)
    if action == "regenerate":
        request = {**version, "group": MESH_DIR}
        return client.post(PREFIX + "/merge/regenerate", json=request, headers=WRITE)
    if action == "upload":
        archive = _mesh_zip(tmp_path / "repos/aero" / MESH_DIR)
        return client.post(
            PREFIX + "/merge/upload",
            data={"branch": "main", "group": MESH_DIR},
            files={"archive": ("mesh.zip", archive, "application/zip")},
            headers=WRITE,
        )
    return client.put(PREFIX + "/merge", params=version, headers=WRITE)


@pytest.mark.parametrize(
    ("action", "method"),
    [
        ("region", "resolve_mesh_region"),
        ("group", "resolve_mesh_whole_group"),
        ("file", "resolve"),
        ("accept", "accept_mesh_candidate"),
        ("regenerate", "adopt_mesh_result"),
        ("upload", "adopt_mesh_result"),
        ("complete", "finish_merge_v2"),
    ],
)
def test_mesh_review_writes(tmp_path, monkeypatch, caplog, storage_failure, action, method):
    repo, _, _ = _seed_conflict_repo(tmp_path / "repos/aero")
    tip = repo.resolve_rev("main")
    plugin = SimpleNamespace(
        regenerate_polymesh=lambda **_: {"mesh_dir": str(repo.root / MESH_DIR)}
    )
    monkeypatch.setitem(sys.modules, "talos_openfoam", SimpleNamespace(mesh_regen=plugin))
    monkeypatch.setitem(sys.modules, "talos_openfoam.mesh_regen", plugin)
    app = _make_app(tmp_path, seed_users=True)
    with TestClient(app, base_url="https://talos.test", raise_server_exceptions=False) as client:
        _login(client, "maintainer", "a safe password")
        started = client.post(
            PREFIX + "/merge", json={"branch": "main", "source": "feat"}, headers=WRITE
        )
        assert started.status_code == 200, started.text
        pending = started.json()
        with monkeypatch.context() as patch:
            patch.setattr(TalosRepository, method, _raising(storage_failure))
            response = _review(client, tmp_path, action, pending)
            _assert_sanitized(response, caplog, tmp_path)
        current = client.get(PREFIX + "/merge", params={"branch": "main"}).json()
    assert current["pending"] and current["generation"] == pending["generation"]
    assert repo.resolve_rev("main") == tip


def test_opening_a_local_project(tmp_path, monkeypatch, caplog, storage_failure):
    repo, _ = _seed(tmp_path / "repo")
    app = create_app(ServerSettings(projects_file=tmp_path / "projects.json"))
    with TestClient(app, raise_server_exceptions=False) as client:
        body = {"path": str(repo.root)}
        with monkeypatch.context() as patch:
            patch.setattr(TalosRepository, "open", _raising(storage_failure))
            response = client.post("/api/projects", json=body, headers=WRITE)
            _assert_sanitized(response, caplog, tmp_path)
        assert client.post("/api/projects", json=body, headers=WRITE).status_code == 201


def test_a_run_records_only_the_reference(
    fixture_plugin, tmp_path, monkeypatch, caplog, storage_failure
):
    app = create_app(ServerSettings(data_dir=tmp_path / "data"))
    with TestClient(app) as client:
        project = {"name": "wing", "template": "fixture-panel"}
        assert client.post("/api/projects", json=project, headers=WRITE).status_code == 201
        monkeypatch.setattr(TalosRepository, "record_run", _raising(storage_failure))
        request = {"rev": "main", "profile": "fast"}
        started = client.post(WING + "/runs", json=request, headers=WRITE)
        assert started.status_code == 202, started.text
        run_id = started.json()["id"]
        with client.websocket_connect(f"/ws/repos/wing/runs/{run_id}") as events:
            while (event := events.receive_json())["type"] not in {"done", "error"}:
                pass
        assert event["type"] == "error"
        run = RunStore(app.state.projects.open("wing").root).get_run(run_id)
    assert run["state"] == "failed"
    assert str(tmp_path) not in run["error"]
    reference = run["error"].rsplit(" ", 1)[1]
    assert any(reference in record.getMessage() for record in caplog.records)


class _Source:
    def __init__(self, repo):
        self.repo = repo

    def __enter__(self):
        return self

    def __exit__(self, *_):
        return None

    def exists(self, key):
        return True

    def get(self, key):
        kind, *_, hash_id = key.split("/")
        return self.repo.export_raw_blob(kind.removesuffix("s"), hash_id)


def test_a_network_fetch_confirms_what_it_reuses(tmp_path, monkeypatch, storage_failure):
    source, tip = _seed(tmp_path / "source")
    target = TalosRepository.init(tmp_path / "target")
    inventory = source.collect_sync_inventory(tip)
    for kind in ("chunk", "layout", "object"):
        for hash_id in inventory[kind + "s"]:
            target.import_raw_blob(kind, hash_id, source.export_raw_blob(kind, hash_id))
            assert _Source(source).get(blob_key(kind, hash_id))
    confirmed, indexed = {}, []
    original = TalosRepository._confirm_raw_blobs

    def confirm(repo, kind, hash_ids):
        confirmed[kind] = set(hash_ids)
        if kind == "object":
            raise storage_failure
        return original(repo, kind, hash_ids)

    def fetch():
        report = transfer_report("fetch", "origin", "main", tip)
        download_revision(target, _Source(source), tip, False, report)

    with monkeypatch.context() as patch:
        patch.setattr(TalosRepository, "_confirm_raw_blobs", confirm)
        patch.setattr(TalosRepository, "index_imported_snapshot", lambda _, id: indexed.append(id))
        with pytest.raises(StorageDurabilityError):
            fetch()
    assert confirmed == {kind: set(inventory[kind + "s"]) for kind in ("chunk", "layout", "object")}
    assert not indexed
    fetch()
    assert target.read_snapshot_file(tip, "a.txt") == b"one\n"


def test_hydration_stops_at_a_storage_failure(tmp_path, monkeypatch, storage_failure):
    source, tip = _seed(tmp_path / "source")
    chunk = source.collect_sync_inventory(tip)["chunks"][0]
    opened = []

    def backend(spec, _token):
        opened.append(spec["url"])
        return _Source(source)

    monkeypatch.setattr(hydrate, "open_backend", backend)
    monkeypatch.setattr(TalosRepository, "check_remote_allowed", lambda *_: None)
    monkeypatch.setattr(TalosRepository, "has_raw_blob", lambda _, kind, hash_id: hash_id != chunk)
    remotes = {name: {"url": f"https://{name}.test"} for name in ("first", "second")}
    monkeypatch.setattr(TalosRepository, "remote_list", lambda _: remotes)
    with monkeypatch.context() as patch:
        patch.setattr(TalosRepository, "import_raw_blob", _raising(storage_failure))
        with pytest.raises(StorageDurabilityError):
            hydrate.fetch_hydration_chunks(source, ["a.txt", "b.bin"])
    assert opened == ["https://first.test"]
