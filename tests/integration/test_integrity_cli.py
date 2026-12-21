import json
import sqlite3

import pytest


def make_lazy_snapshot(cli, root):
    (root / "model.bin").write_bytes(bytes(range(256)))
    cli(root, "add", "--lazy", "model.bin")
    return json.loads(cli(root, "commit", "-m", "lazy model", "--json"))["snapshot_id"]


@pytest.mark.parametrize("remote", ["none", "configured", "published"])
def test_fsck_reports_lost_local_lazy_chunk(cli, tmp_path, remote):
    source, storage = (tmp_path / part for part in ("source", "storage"))
    cli(tmp_path, "init", source, "--offline")
    snapshot = make_lazy_snapshot(cli, source)
    if remote != "none":
        cli(source, "remote", "add", "origin", storage)
    if remote == "published":
        cli(source, "push", "origin", "main")
    cli(source, "checkout", snapshot, "--lazy")
    assert not (source / "model.bin").exists()
    chunk = next((source / ".talos" / "store" / "chunks").rglob("*.chk"))
    chunk.unlink()
    report = json.loads(cli(source, "fsck", "--json", error="errors"))
    assert any(chunk.stem in error for error in report["errors"])
    assert not report["deferred"]


def test_fsck_preserves_legacy_lazy_clones_but_checks_hydrated_worktrees(cli, tmp_path):
    source, storage, clone, linked = (
        tmp_path / part for part in ("source", "storage", "clone", "linked")
    )
    cli(tmp_path, "init", source)
    snapshot = make_lazy_snapshot(cli, source)
    cli(source, "remote", "add", "origin", storage)
    cli(source, "push")
    cli(tmp_path, "clone", storage, clone, "--lazy")
    assert not (clone / ".talos" / "promises-v1.json").exists()
    report = json.loads(cli(clone, "fsck", "--json"))
    assert not report["errors"] and len(report["deferred"]) == 1

    cli(clone, "hydrate", "model.bin")
    cli(clone, "worktree", "add", linked, snapshot, "--detach")
    cli(clone, "checkout", snapshot, "--lazy")
    assert not (clone / "model.bin").exists()
    assert (linked / "model.bin").read_bytes() == bytes(range(256))
    chunk = next((clone / ".talos" / "store" / "chunks").rglob("*.chk"))
    chunk.unlink()
    for root in (clone, linked):
        report = json.loads(cli(root, "fsck", "--json", error="errors"))
        assert any(chunk.stem in error for error in report["errors"])
        assert not report["deferred"]


def test_fsck_checks_head_ref_and_distinguishes_unborn_workspace(cli, tmp_path):
    cli(tmp_path, "init", ".")
    assert not json.loads(cli(tmp_path, "fsck", "--json"))["errors"]
    snapshot = make_lazy_snapshot(cli, tmp_path)
    control = tmp_path / ".talos"
    head = control / "HEAD"
    head.write_text("ref: refs/heads/not-found\n")
    report = json.loads(cli(tmp_path, "fsck", "--json", error="dangling symbolic ref"))
    assert any("HEAD" in error and "refs/heads/not-found" in error for error in report["errors"])

    head.write_text("ref: refs/tags/not-a-branch\n")
    cli(tmp_path, "fsck", "--json", error="invalid symbolic HEAD target")
    head.write_text("ref: refs/heads/main\n")
    missing = "a" * 64
    assert missing != snapshot
    with sqlite3.connect(control / "index.sqlite") as db:
        db.execute(
            "UPDATE refs SET target_snapshot_id = ? WHERE name = 'refs/heads/main'", [missing]
        )
    cli(
        tmp_path,
        "fsck",
        "--json",
        error=f"ref 'refs/heads/main' points to missing snapshot {missing}",
    )
    with sqlite3.connect(control / "index.sqlite") as db:
        db.execute("DELETE FROM refs")
    cli(tmp_path, "fsck", "--json", error="dangling symbolic ref 'refs/heads/main'")
