from __future__ import annotations

from pathlib import Path

import pytest
from fastapi.testclient import TestClient
from talos_ci import TalosRepository
from talos_ci.server import ServerSettings, create_app

WRITE = {"X-Talos-Request": "1"}
BINARY = bytes(range(256)) * 4096


def _server(tmp_path: Path) -> tuple[TestClient, TalosRepository, str]:
    repo = TalosRepository.init(tmp_path / "data" / "repos" / "wing")
    files = {"cad/part.step": BINARY, "cad/other.txt": b"other\n", "run.sh": b"#!/bin/sh\n"}
    for name, data in files.items():
        path = repo.root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data)
    (repo.root / "run.sh").chmod(0o755)
    repo.add(list(files))
    tip = repo.commit("seed")
    app = create_app(ServerSettings(data_dir=tmp_path / "data", accounts_enabled=True))
    for name in ("alice", "bob"):
        app.state.accounts.add_user(name, f"{name}-safe-password", admin=True)
    client = TestClient(app, base_url="https://talos.test")
    _login(client, "alice")
    return client, repo, tip


def _login(client: TestClient, name: str) -> None:
    body = {"username": name, "password": f"{name}-safe-password"}
    response = client.post("/api/session", json=body, headers=WRITE)
    assert response.status_code == 200, response.text


def _commit(client: TestClient, parent: str | None, changes: list[dict]):
    body = {"branch": "main", "parent": parent, "message": "change", "changes": changes}
    return client.post("/api/repos/wing/commits", json=body, headers=WRITE)


def _move(old: str, new: str) -> list[dict]:
    return [{"path": new, "text": None, "source": old}, {"path": old, "text": None}]


def _tree(client: TestClient, rev: str = "main", **params) -> dict[str, dict]:
    response = client.get("/api/repos/wing/tree", params={"rev": rev, **params})
    assert response.status_code == 200, response.text
    return {entry["path"]: entry for entry in response.json()["entries"]}


def test_rename_binary_keeps_bytes_and_mode(tmp_path: Path) -> None:
    client, repo, tip = _server(tmp_path)
    before = _tree(client)
    response = _commit(
        client, tip, _move("cad/part.step", "geometry/wing.step") + _move("run.sh", "bin/run.sh")
    )
    assert response.status_code == 201, response.text
    snapshot = response.json()["snapshot_id"]
    after = _tree(client, snapshot)
    assert set(after) == {"geometry/wing.step", "cad/other.txt", "bin/run.sh"}
    assert after["geometry/wing.step"]["artifact_id"] == before["cad/part.step"]["artifact_id"]
    assert repo.read_snapshot_file(snapshot, "geometry/wing.step") == BINARY
    assert after["bin/run.sh"]["mode"] == before["run.sh"]["mode"] == "0755"


def test_copy_keeps_source(tmp_path: Path) -> None:
    client, repo, tip = _server(tmp_path)
    changes = [{"path": "cad/copy.step", "text": None, "source": "cad/part.step"}]
    response = _commit(client, tip, changes)
    assert response.status_code == 201, response.text
    snapshot = response.json()["snapshot_id"]
    for path in ("cad/part.step", "cad/copy.step"):
        assert repo.read_snapshot_file(snapshot, path) == BINARY


@pytest.mark.parametrize(
    ("changes", "status", "detail"),
    [
        ([{"path": "a", "text": "x", "source": "cad/part.step"}], 400, "not both"),
        ([{"path": "a", "text": None, "source": "missing.step"}], 400, "does not exist"),
        ([{"path": "a", "text": None, "source": "../secret"}], 400, "Invalid repository path"),
        ([{"path": "a", "text": None, "source": ".talos/config.toml"}], 400, "Invalid"),
        ([{"path": "../a", "text": None, "source": "cad/part.step"}], 400, "Invalid"),
        (_move("cad/part.step", "cad/other.txt"), 409, "already exists"),
        ([{"path": "run.sh", "text": None, "source": "run.sh"}], 409, "already exists"),
        ([{"path": "cad", "text": None, "source": "run.sh"}], 409, "clashes"),
    ],
)
def test_refused_copies_leave_branch_alone(
    tmp_path: Path, changes: list[dict], status: int, detail: str
) -> None:
    client, repo, tip = _server(tmp_path)
    response = _commit(client, tip, changes)
    assert response.status_code == status, response.text
    assert detail in response.json()["detail"]
    assert repo.get_snapshot("main")["id"] == tip


def test_copy_requires_parent(tmp_path: Path) -> None:
    client, _, _ = _server(tmp_path)
    response = _commit(client, None, [{"path": "a", "text": None, "source": "run.sh"}])
    assert response.status_code == 400, response.text
    assert "parent snapshot" in response.json()["detail"]


def test_lock_blocks_rename_but_not_copy(tmp_path: Path) -> None:
    client, repo, tip = _server(tmp_path)
    lock = client.post("/api/repos/wing/locks", json={"path": "cad/part.step"}, headers=WRITE)
    assert lock.status_code == 200, lock.text
    _login(client, "bob")
    response = _commit(client, tip, _move("cad/part.step", "cad/renamed.step"))
    assert response.status_code == 423, response.text
    assert "locked by alice" in response.json()["detail"]
    assert repo.get_snapshot("main")["id"] == tip
    copy = [{"path": "cad/copy.step", "text": None, "source": "cad/part.step"}]
    assert _commit(client, tip, copy).status_code == 201


def test_lock_on_destination_blocks_rename(tmp_path: Path) -> None:
    client, _, tip = _server(tmp_path)
    lock = client.post("/api/repos/wing/locks", json={"path": "cad/new.step"}, headers=WRITE)
    assert lock.status_code == 200, lock.text
    _login(client, "bob")
    response = _commit(client, tip, _move("cad/part.step", "cad/new.step"))
    assert response.status_code == 423, response.text


def test_tree_sizes_are_opt_in_and_null_without_metadata(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    client, _, _ = _server(tmp_path)
    assert all("size_bytes" not in entry for entry in _tree(client).values())
    sized = _tree(client, sizes="true")
    assert sized["cad/part.step"]["size_bytes"] == len(BINARY)
    assert sized["cad/other.txt"]["size_bytes"] == 6

    missing = sized["cad/part.step"]["artifact_id"]
    original = TalosRepository.get_artifact

    def get_artifact(repository: TalosRepository, artifact_id: str):
        if artifact_id == missing:
            raise RuntimeError("object not found")
        return original(repository, artifact_id)

    monkeypatch.setattr(TalosRepository, "get_artifact", get_artifact)
    partial = _tree(client, sizes="true")
    assert partial["cad/part.step"]["size_bytes"] is None
    assert partial["cad/other.txt"]["size_bytes"] == 6
