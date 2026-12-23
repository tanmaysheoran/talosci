from fastapi.testclient import TestClient
from talos_ci.server import mesh_merges
from test_hosted_mesh_merge import WRITE, _login, _make_app, _seed_conflict_repo
from test_polymesh_merge_cli import MESH_DIR

PREFIX = "/api/repos/aero"


def _pending(client, strategy):
    _login(client, "maintainer", "a safe password")
    response = client.post(
        PREFIX + "/merge",
        json={"branch": "main", "source": "feat", "strategy": strategy},
        headers=WRITE,
    )
    assert response.status_code == 200, response.text
    pending = response.json()
    assert pending["pending"]
    choice = {
        "branch": "main",
        "operation_id": pending["operation_id"],
        "expected_generation": pending["generation"],
        "path": MESH_DIR,
        "whole_mesh": True,
        "side": "theirs",
    }
    resolved = client.post(PREFIX + "/resolve", json=choice, headers=WRITE)
    assert resolved.status_code == 200, resolved.text
    return {
        "branch": "main",
        "operation_id": pending["operation_id"],
        "expected_generation": resolved.json()["generation"],
    }


def test_review_rejects_old_tab_policy_change_and_deleted_named_source(tmp_path):
    repo, _, _ = _seed_conflict_repo(tmp_path / "repos/aero")
    tip = repo.resolve_rev("main")
    app = _make_app(tmp_path, seed_users=True)
    with TestClient(app, base_url="https://talos.test") as client:
        params = _pending(client, "default")
        for key, value in [("operation_id", "old"), ("expected_generation", 1)]:
            stale = {**params, key: value}
            for fn in [client.put, client.delete]:
                assert fn(PREFIX + "/merge", params=stale, headers=WRITE).status_code == 409
        repo.config_set("merge.mesh.auto_merge", "off")
        assert client.put(PREFIX + "/merge", params=params, headers=WRITE).status_code == 409
        repo.config_set("merge.mesh.auto_merge", "independent")
        repo.branch_delete("feat", force=True)
        assert client.put(PREFIX + "/merge", params=params, headers=WRITE).status_code == 409
        assert repo.resolve_rev("main") == tip
        assert client.delete(PREFIX + "/merge", params=params, headers=WRITE).status_code == 200


def test_squash_retries_use_one_prepared_snapshot_after_lock_and_receipt_failure(tmp_path, monkeypatch):
    repo, _, _ = _seed_conflict_repo(tmp_path / "repos/aero")
    tip = repo.resolve_rev("main")
    path = MESH_DIR + "/points"
    expected = repo.read_snapshot_file("feat", path)
    app = _make_app(tmp_path, seed_users=True)
    with TestClient(app, base_url="https://talos.test", raise_server_exceptions=False) as client:
        params = _pending(client, "squash")
        repo.lock(path, owner="another", reason="review")
        blocked = client.put(PREFIX + "/merge", params=params, headers=WRITE)
        assert blocked.status_code == 423, blocked.text
        assert repo.resolve_rev("main") == tip
        location = mesh_merges.merge_root(repo, "main")
        prepared = mesh_merges.read_merge_state(location)["prepared_snapshot"]
        assert prepared != tip
        paused = client.get(PREFIX + "/merge", params={"branch": "main"}).json()
        assert paused["status"] == "prepared"
        assert paused["operation_id"] == params["operation_id"]
        assert paused["permissions"]["can_abort"]
        repo.unlock(path, force=True)
        original = mesh_merges.write_merge_state

        def interrupt_receipt(location, state):
            if state.get("published_snapshot"):
                raise OSError("interrupted after branch update")
            original(location, state)

        with monkeypatch.context() as patch:
            patch.setattr(mesh_merges, "write_merge_state", interrupt_receipt)
            assert client.put(PREFIX + "/merge", params=params, headers=WRITE).status_code == 500
        assert repo.resolve_rev("main") == prepared
        view = client.get(PREFIX + "/merge", params={"branch": "main"})
        assert view.json()["published_snapshot"] == prepared
        assert view.json()["permissions"]["can_approve"]
        assert not view.json()["permissions"]["can_abort"]
        assert client.delete(PREFIX + "/merge", params=params, headers=WRITE).status_code == 409
        assert location.exists()
        done = client.put(PREFIX + "/merge", params=params, headers=WRITE)
        assert done.status_code == 200, done.text
        assert done.json()["published_snapshot"] == prepared
        assert repo.get_snapshot("main")["snapshot"]["parents"] == [tip]
        assert repo.read_snapshot_file("main", path) == expected
        assert not location.exists()


def test_review_recovers_version_when_scratch_decision_precedes_state_write(tmp_path):
    repo, _, _ = _seed_conflict_repo(tmp_path / "repos/aero")
    app = _make_app(tmp_path, seed_users=True)
    with TestClient(app, base_url="https://talos.test") as client:
        params = _pending(client, "default")
        location = mesh_merges.merge_root(repo, "main")
        state = mesh_merges.read_merge_state(location)
        state["generation"] -= 1
        mesh_merges.write_merge_state(location, state)
        stale = {**params, "expected_generation": state["generation"]}
        view = client.get(PREFIX + "/merge", params={"branch": "main"}).json()
        assert view["generation"] == params["expected_generation"]
        preview = {**stale, "group": MESH_DIR, "side": "ours"}
        assert client.get(PREFIX + "/merge/preview", params=preview).status_code == 409
        assert client.delete(PREFIX + "/merge", params=stale, headers=WRITE).status_code == 409
        assert client.put(PREFIX + "/merge", params=params, headers=WRITE).status_code == 200
        assert not location.exists()
