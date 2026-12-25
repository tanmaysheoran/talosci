from __future__ import annotations

import json
import os
from dataclasses import replace
from pathlib import Path
from types import SimpleNamespace

import pytest
from fastapi.testclient import TestClient
from talos_ci import TalosRepository
from talos_ci.server.app import create_app
from talos_ci.server.settings import ServerSettings

WRITE = {"X-Talos-Request": "1"}


def _client(settings: ServerSettings, host: str = "127.0.0.1") -> TestClient:
    return TestClient(create_app(settings), client=(host, 50124))


def _list(client: TestClient) -> dict:
    response = client.get("/api/projects?summary=1")
    assert response.status_code == 200, response.text
    return response.json()


def _register(client: TestClient, path: Path) -> dict:
    response = client.post("/api/projects", json={"path": str(path)}, headers=WRITE)
    assert response.status_code == 201, response.text
    return response.json()


def _action(client: TestClient, project: dict, action: str = "delete", **body):
    payload = {"action": action}
    if action == "delete":
        payload.update(confirm_name=project["name"], delete_token=project["delete_token"])
    return client.request("DELETE", f"/api/projects/{project['id']}", json=payload | body, headers=WRITE)


@pytest.fixture
def local(tmp_path: Path, monkeypatch):
    config = tmp_path / "configuration"
    monkeypatch.setenv("TALOS_CONFIG_DIR", str(config))
    root = TalosRepository.init(tmp_path / "test-project").root
    return ServerSettings(initial_project=root, projects_file=config / "projects.json"), root


def test_removal_survives_implicit_restart_and_explicit_open(local) -> None:
    settings, root = local
    with _client(settings) as client:
        project = _list(client)["projects"][0]
        tracked = root / "tracked.txt"
        tracked.write_text("tracked")
        repo = TalosRepository.open(root)
        repo.add([tracked.name])
        repo.commit("Initial snapshot", author="local")
        untracked = root / "untracked.txt"
        untracked.write_text("keep me")
        other = TalosRepository.init(root.parent / "other").root
        other_project = _register(client, other)
        assert _list(client)["default"] == project["id"]
        response = _action(client, project, "remove")
        assert response.json() == {"id": project["id"], "action": "remove"}
        assert _list(client)["default"] == other_project["id"]
        assert _action(client, project, "remove").status_code == 404

    assert untracked.read_text() == "keep me"
    assert repo.log(limit=1)[0]["message"] == "Initial snapshot"
    assert [item["id"] for item in json.loads(settings.projects_file.read_text())] == [other_project["id"]]
    with _client(settings) as restarted:
        assert _list(restarted)["default"] == other_project["id"]
    with _client(replace(settings, initial_project_explicit=True)) as explicit:
        assert _list(explicit)["default"] == project["id"]
        assert _action(explicit, project, "remove").status_code == 200
        assert _register(explicit, root)["id"] == project["id"]


@pytest.mark.parametrize("missing", ["root", "control"])
def test_missing_project_is_never_recreated_or_opened_through_parent(local, monkeypatch, missing) -> None:
    settings, root = local
    project = _list(_client(settings))["projects"][0]
    assert "delete_token" in project
    absent = root if missing == "root" else root / ".talos"
    absent.rename(root.with_name("moved"))
    parent = TalosRepository.init(root.parent).root
    real_open = TalosRepository.open

    def unexpected_open(path):
        assert Path(path) != root
        return real_open(path)

    monkeypatch.setattr(TalosRepository, "open", unexpected_open)
    with _client(settings) as restarted:
        stale = _list(restarted)["projects"][0]
        assert "error" in stale and "delete_token" not in stale
        assert restarted.get(f"/api/repos/{project['id']}/status").status_code == 404
        assert _action(restarted, project).status_code == 409
        assert not absent.exists()
        assert not (parent / ".talos" / "workbench").exists()
        assert _action(restarted, project, "remove").status_code == 200
        assert _list(restarted)["default"] is None


def test_delete_requires_name_token_and_origin_then_erases_files(local) -> None:
    settings, root = local
    outside = root.with_name("outside")
    outside.mkdir()
    kept = outside / "keep"
    kept.write_text("untouched")
    (root / "link").symlink_to(outside, target_is_directory=True)
    repo = TalosRepository.open(root)
    tracked = root / "tracked.txt"
    tracked.write_text("committed")
    repo.add([tracked.name])
    repo.commit("Initial snapshot", author="local")
    (root / "untracked.txt").write_text("untracked")
    with _client(settings) as client:
        project = _list(client)["projects"][0]
        endpoint = f"/api/projects/{project['id']}"
        payload = {"action": "delete", "confirm_name": project["name"], "delete_token": project["delete_token"]}
        assert client.request("DELETE", endpoint, json=payload).status_code == 403
        assert client.request("DELETE", endpoint, json=payload, headers=WRITE | {"Origin": "https://foreign.invalid"}).status_code == 403
        assert _action(client, project, confirm_name=project["name"].upper()).status_code == 422
        assert _action(client, project, delete_token=None).status_code == 422
        assert _action(client, project, delete_token="invalid-token").status_code == 409
        assert _action(client, project, path=str(outside)).status_code == 422
        assert tracked.exists()
        result = _action(client, project)
        assert result.status_code == 200, result.text
        assert result.json() == {"id": project["id"], "action": "delete"}
        assert _list(client)["projects"] == []
    assert not root.exists()
    assert kept.read_text() == "untouched"
    with _client(settings) as restarted:
        assert _list(restarted)["projects"] == []
    assert not root.exists()


@pytest.mark.parametrize("action", ["remove", "delete"])
def test_project_actions_reject_non_loopback_peers(local, action) -> None:
    settings, root = local
    with _client(settings, "192.0.2.50") as client:
        project = _list(client)["projects"][0]
        response = client.request(
            "DELETE", f"/api/projects/{project['id']}",
            json={"action": action, "confirm_name": project["name"], "delete_token": project["delete_token"]},
            headers=WRITE | {"X-Forwarded-For": "127.0.0.1"},
        )
        assert response.status_code == 403
    assert root.is_dir()


@pytest.mark.parametrize("mode", ["standalone", "server"])
def test_project_actions_require_local_registry(tmp_path: Path, mode: str) -> None:
    data = tmp_path / "shared"
    app = create_app(ServerSettings(data_dir=data, accounts_enabled=mode == "server"))
    if mode == "server":
        app.state.accounts.add_user("admin", "pass1234", admin=True)
    with TestClient(app, client=("::1", 50124)) as client:
        if mode == "server":
            assert client.post("/api/session", json={"username": "admin", "password": "pass1234"}, headers=WRITE).status_code == 200
        for action in ("remove", "delete"):
            response = client.request("DELETE", "/api/projects/missing", json={"action": action}, headers=WRITE)
            assert response.status_code == 403, response.text


@pytest.mark.parametrize("replacement", ["repo", "root-symlink", "control-symlink"])
def test_delete_refuses_replacements_even_when_registered(local, replacement) -> None:
    settings, root = local
    with _client(settings) as client:
        project = _list(client)["projects"][0]
        if replacement == "control-symlink":
            relocated = root / ".talos-old"
            (root / ".talos").rename(relocated)
            (root / ".talos").symlink_to(relocated, target_is_directory=True)
        else:
            relocated = root.with_name("old")
            root.rename(relocated)
            if replacement == "root-symlink":
                root.symlink_to(relocated, target_is_directory=True)
            else:
                TalosRepository.init(root)
        response = _action(client, project)
        assert response.status_code == 409, response.text
        assert _list(client)["projects"][0]["id"] == project["id"]
        assert root.exists()
        assert relocated.is_dir()


@pytest.mark.parametrize("restriction", ["nested", "protected", "path-lock", "write-lock", "pending", "mount", "job", "linked"])
def test_delete_checks_safety_before_touching_files(local, monkeypatch, restriction) -> None:
    settings, root = local
    kept = root / "keep.txt"
    kept.write_text("keep")
    repo = TalosRepository.open(root)
    if restriction == "nested":
        (root / "submodule" / ".git").mkdir(parents=True)
    elif restriction == "protected":
        monkeypatch.setenv("TALOS_CONFIG_DIR", str(root / "config"))
    elif restriction == "path-lock":
        repo.add([kept.name])
        repo.commit("Initial snapshot", author="local")
        repo.lock(kept.name, reason="editing")
    elif restriction == "pending":
        (root / ".talos" / "SEQUENCER").write_text("cherry-pick")
    elif restriction == "mount":
        monkeypatch.setattr("talos_ci.server.project_files.has_mounts", lambda _: True)
    elif restriction == "linked":
        repo.add([kept.name])
        repo.commit("Initial snapshot", author="local")
        repo.worktree_add(root.with_name("linked"), "HEAD", detached=True)
    with _client(settings) as client:
        project = _list(client)["projects"][0]
        if restriction == "job":
            client.app.state.jobs.active_jobs["test"] = SimpleNamespace(root=root)
        if restriction == "write-lock":
            import fcntl

            with (root / ".talos" / "write.lock").open("r+b") as lock:
                fcntl.flock(lock, fcntl.LOCK_EX)
                assert _action(client, project).status_code == 423
        else:
            response = _action(client, project)
            assert response.status_code == (423 if restriction == "job" else 409), response.text
        assert kept.read_text() == "keep"
        assert (root / ".talos").is_dir()
        assert _list(client)["projects"][0]["id"] == project["id"]


def test_delete_failure_preserves_registration(local, monkeypatch) -> None:
    settings, root = local
    (root / "untracked.txt").write_text("keep")
    head = (root / ".talos" / "HEAD").read_bytes()
    with _client(settings) as client:
        project = _list(client)["projects"][0]
        unlink = os.unlink

        def refuse_to_unlink(name, *args, **kwargs):
            if name == "untracked.txt":
                assert not root.exists()
                raise PermissionError("no access")
            return unlink(name, *args, **kwargs)

        monkeypatch.setattr("talos_ci.server.project_files.os.unlink", refuse_to_unlink)
        response = _action(client, project)
        assert response.status_code == 403, response.text
        assert (root / ".talos" / "HEAD").read_bytes() == head
        assert (root / "untracked.txt").read_text() == "keep"
        assert _list(client)["projects"][0]["id"] == project["id"]


def test_delete_working_directory_and_restart(local) -> None:
    settings, root = local
    settings = replace(settings, initial_project=".")
    cwd = os.open(".", os.O_RDONLY | os.O_DIRECTORY)
    try:
        os.chdir(root)
        with _client(settings) as client:
            project = _list(client)["projects"][0]
            response = _action(client, project)
            assert response.status_code == 200, response.text
        with _client(settings) as restarted:
            assert _list(restarted)["projects"] == []
    finally:
        os.fchdir(cwd)
        os.close(cwd)
