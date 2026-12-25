import os
import sqlite3

import pytest
from talos_ci import TalosRepository
from test_cli_worktree_history import cli, data, diamond


def test_adaptive_storage_is_a_local_preference(tmp_path, monkeypatch):
    monkeypatch.setenv("TALOS_CONFIG_DIR", str(tmp_path / "global"))
    root = TalosRepository.init(tmp_path / "root", offline=True).root
    key = "codec.adaptive"
    assert cli(root, "config", key).stdout.strip() == "auto"
    cli(root, "config", key, "true")
    assert data(root, "config", "--list", "--json")[key] == "true"
    assert key not in data(root, "config", "--global", "--list", "--json")
    cli(root, "config", "--unset", key)
    assert key not in data(root, "config", "--list", "--json")
    assert TalosRepository.open(root).config_get(key) == "auto"
    cli(root, "config", key, "false")
    assert data(root, "config", "--list", "--json")[key] == "false"


@pytest.mark.parametrize(
    "args",
    [
        (
            "models/data.dat",
            "models/deleted.txt",
            "models/pending.txt",
            "models/discarded.dat",
            "models/ignored.dat",
        ),
        ("models",),
        (".",),
        ("-A",),
        ("-u",),
        ("-u", "models"),
    ],
)
def test_add_honors_new_ignores_only_for_untracked_paths(tmp_path, args):
    repo = TalosRepository.init(tmp_path)
    models = tmp_path / "models"
    models.mkdir()
    (models / "data.dat").write_text("old")
    (models / "deleted.txt").write_text("old")
    repo.add(["models"])
    repo.commit("tracked files")
    (models / "pending.txt").write_text("old")
    (models / "discarded.dat").write_text("old")
    repo.add(["models"])

    (tmp_path / ".talosignore").write_text("*.dat\n!.talos/local.dat\n!.git/local.dat\n")
    (models / ".talosignore").write_text("*.txt\n")
    tracked = models / "data.dat"
    stat = tracked.stat()
    tracked.write_text("new")
    os.utime(tracked, ns=(stat.st_atime_ns, stat.st_mtime_ns))
    (models / "deleted.txt").unlink()
    (models / "pending.txt").write_text("new")
    (models / "discarded.dat").unlink()
    (models / "ignored.dat").write_text("untracked")
    (models / "ignored.txt").write_text("untracked")
    (tmp_path / ".git").mkdir()
    for directory in [".git", ".talos"]:
        (tmp_path / directory / "local.dat").write_text("private")

    cli(tmp_path, "add", *args)
    staged = {row["path"]: row["op"] for row in repo.status()["staged"]}
    assert {path: op for path, op in staged.items() if not path.endswith(".talosignore")} == {
        "models/data.dat": "modify",
        "models/deleted.txt": "delete",
        "models/pending.txt": "add",
    }
    for directory in [".git", ".talos"]:
        assert (
            "unsafe workspace path" in cli(tmp_path, "add", f"{directory}/local.dat", code=1).stderr
        )
    tip = repo.commit("update known files")
    assert repo.read_snapshot_file(tip, "models/data.dat") == b"new"
    assert repo.read_snapshot_file(tip, "models/pending.txt") == b"new"


def test_worktree_refuses_occupied_primary_branch_before_registration(tmp_path):
    root = tmp_path / "primary"
    repo = TalosRepository.init(root)
    (root / "file").write_text("model")
    repo.add(["file"])
    tip = repo.commit("base")
    with sqlite3.connect(root / ".talos" / "index.sqlite") as db:
        db.execute(
            """CREATE TRIGGER fail_worktree_cleanup BEFORE DELETE ON linked_worktrees
            BEGIN SELECT RAISE(ABORT, 'cleanup blocked'); END"""
        )
    target = tmp_path / "linked"
    error = cli(root, "worktree", "add", str(target), "main", code=1)
    assert "branch 'main' is checked out" in error.stderr
    assert not target.exists()
    assert data(root, "worktree", "list", "--json") == [
        {"root": str(root), "primary": True, "branch": "main", "snapshot_id": tip}
    ]


def test_graph_rebase_requires_resolved_and_staged_content_before_advancing(tmp_path):
    root = TalosRepository.init(tmp_path).root
    _, _, _, merged, _ = diamond(root, conflicting=True)
    result = data(root, "rebase", "--rebase-merges", "main", "--json", code=1)
    assert result["status"] == "conflict"
    paused_at = result["snapshot_id"]
    repo = TalosRepository.open(root)
    assert "resolve pending conflicts" in cli(root, "rebase", "--continue", code=1).stderr
    cli(root, "resolve", "shared.txt", "--ours")
    shared = root / "shared.txt"
    shared.write_text("unstaged edit\n")
    assert "stage or restore working-tree edits" in cli(root, "rebase", "--continue", code=1).stderr
    assert repo.resolve_rev("HEAD") == paused_at
    assert repo.resolve_rev("topic") == merged
    assert shared.read_text() == "unstaged edit\n"
    cli(root, "restore", "shared.txt")
    tip = data(root, "rebase", "--continue", "--json")["snapshot_id"]
    assert tip != merged
    assert len(repo.get_snapshot(tip)["snapshot"]["parents"]) == 2
    assert repo.read_snapshot_file(tip, "shared.txt") == b"onto\n"
