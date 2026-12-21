import json
import sqlite3

import pytest
from talos_ci import TalosRepository


@pytest.fixture
def repo(tmp_path):
    return TalosRepository.init(tmp_path)


def save(repo, data, path="file.txt"):
    (repo.root / path).write_bytes(data)
    repo.add([path])
    return repo.commit("save " + path, author="Engineer")


def test_checkout_merge_and_hydrate_preserve_files(repo):
    base = save(repo, b"main")
    repo.branch_create("other")
    repo.checkout("other")
    tip = save(repo, b"important", "future.txt")
    repo.checkout("main")
    f = repo.root / "future.txt"
    f.write_bytes(b"newer")
    for action in [
        lambda: repo.checkout("other", force=True),
        lambda: repo.merge("other"),
        lambda: repo.integrate_fast_forward("main", tip, force=True),
    ]:
        with pytest.raises(RuntimeError, match="untracked"):
            action()
        assert repo.resolve_rev("HEAD") == base
        assert f.read_bytes() == b"newer"
    f.unlink()
    repo.merge("other")
    f.write_bytes(b"edited")
    with pytest.raises(RuntimeError, match="modified"):
        repo.hydrate(["future.txt"])
    assert f.read_bytes() == b"edited"


def test_unsafe_paths_and_nonempty_clone(repo, tmp_path):
    save(repo, b"main")
    repo.branch_create("other")
    repo.checkout("other")
    (repo.root / "folder").mkdir()
    save(repo, b"source", "folder/nested.txt")
    repo.checkout("main")
    folder = repo.root / "folder"
    if folder.exists():
        folder.rmdir()
    folder.symlink_to(repo.root, target_is_directory=True)
    with pytest.raises(RuntimeError, match="symbolic link"):
        repo.checkout("other", force=True)
    assert not (repo.root / "nested.txt").exists()
    with pytest.raises(RuntimeError, match="empty"):
        repo.clone_local_remote("missing", tmp_path)


def test_hunks_and_read_only_diff(repo):
    original = b"one\r\ntwo\r\nthree\r\nfour\r\nlast"
    save(repo, original)
    file = repo.root / "file.txt"
    updated = original.replace(b"one", b"1").replace(b"last", b"5")
    file.write_bytes(updated)
    objects = list((repo.root / ".talos/store/objects").rglob("*"))
    assert repo.diff()["stat"] == {"insertions": 2, "deletions": 2, "files": 1}
    assert objects == list((repo.root / ".talos/store/objects").rglob("*"))
    hunks = repo.hunks("file.txt", split=True)
    assert len(hunks) == 2
    repo.stage_hunks("file.txt", [hunks[0]["id"]], split=True)
    assert repo.diff(staged=True)["stat"]["insertions"] == 1
    assert repo.diff()["stat"]["insertions"] == 1
    assert file.read_bytes() == updated
    with pytest.raises(RuntimeError, match="changed"):
        repo.stage_hunks("file.txt", [hunks[1]["id"]], split=True)
    repo.commit("first only")
    assert repo.read_snapshot_file("HEAD", "file.txt") == original.replace(b"one", b"1")
    file.write_bytes(b"binary\x00")
    with pytest.raises(RuntimeError):
        repo.hunks("file.txt")


def test_stash_reset_restore_and_move(repo):
    first = save(repo, b"1")
    second = save(repo, b"2")
    path = repo.root / "file.txt"
    repo.reset("HEAD~1", "soft")
    assert repo.resolve_rev("HEAD") == first and repo.status()["staged"]
    repo.reset(second)
    path.write_bytes(b"3")
    repo.add(["file.txt"])
    path.write_bytes(b"4")
    extra = repo.root / "model.step"
    extra.write_bytes(b"untracked")
    repo.stash_push("trial", untracked=True)
    assert path.read_bytes() == b"2" and not extra.exists()
    repo.gc()
    repo.stash_pop(index=True)
    assert extra.read_bytes() == b"untracked" and path.read_bytes() == b"4"
    repo.restore(["file.txt"])
    assert path.read_bytes() == b"3"
    repo.reset(first, "hard")
    assert path.read_bytes() == b"1" and not repo.stash_list()
    backups = [e for e in repo.reflog(all=True) if e["operation"] == "reset_backup"]
    assert backups and repo.read_snapshot_file(backups[0]["new_snapshot"], "file.txt") == b"3"
    repo.mv("file.txt", "moved.txt")
    assert repo.diff(staged=True)["files"][0]["status"] == "renamed"
    repo.commit("move")
    repo.rm("moved.txt", cached=True)
    assert (repo.root / "moved.txt").read_bytes() == b"1"


def test_replay_and_provenance(repo):
    base = save(repo, b"1")
    repo.branch_create("exp")
    other = save(repo, b"new", "other.txt")
    repo.checkout("exp")
    old = save(repo, b"2")
    result = repo.rebase("main")
    assert result["status"] == "complete"
    assert repo.resolve_rev("HEAD^") == other
    assert repo.get_snapshot("HEAD")["snapshot"]["author"] == "Engineer"
    assert repo.rewrite_info()[0]["validation_required"]
    assert repo.rewrite_info()[0]["original"] == old
    assert repo.read_snapshot_file(old, "file.txt") == b"2"
    repo.amend("edited")
    assert repo.resolve_rev("HEAD~2") == base
    repo.revert("HEAD")
    assert (repo.root / "file.txt").read_bytes() == b"1"
    repo.cherry_pick(old, no_commit=True)
    assert repo.status()["staged"]
    assert repo.audit_verify()["valid"]


def test_interrupt_and_abort_replay(repo):
    save(repo, b"base\n")
    repo.branch_create("exp")
    incoming = save(repo, b"incoming\n")
    repo.checkout("exp")
    before = save(repo, b"local\n")
    assert repo.cherry_pick(incoming)["status"] == "conflict"
    repo = TalosRepository.open(repo.root)
    with pytest.raises(RuntimeError):
        repo.checkout("main", force=True)
    repo.resume("cherry-pick", "abort")
    assert repo.resolve_rev("HEAD") == before
    assert (repo.root / "file.txt").read_bytes() == b"local\n"
    repo.cherry_pick(incoming)
    repo.resolve("file.txt", "theirs")
    assert repo.resume("cherry-pick")["status"] == "complete"
    assert (repo.root / "file.txt").read_bytes() == b"incoming\n"


def test_merge_abort_continue_and_text(repo):
    save(repo, b"a\nb\nc\nd\ne\n")
    repo.branch_create("exp")
    save(repo, b"A\nb\nc\nd\ne\n")
    repo.checkout("exp")
    save(repo, b"a\nb\nc\nd\nE\n")
    assert repo.merge("main")["status"] == "merged"
    assert (repo.root / "file.txt").read_bytes() == b"A\nb\nc\nd\nE\n"
    repo.branch_create("third")
    save(repo, b"mine")
    repo.checkout("third")
    before = save(repo, b"theirs")
    assert repo.merge("exp")["status"] == "conflict"
    with pytest.raises(RuntimeError):
        repo.merge_continue()
    repo.merge_abort()
    assert repo.resolve_rev("HEAD") == before
    assert repo.merge("exp")["status"] == "conflict"
    repo.resolve("file.txt", "theirs")
    repo.merge_continue()
    assert repo.resolve_rev("HEAD^2") == repo.resolve_rev("exp")


def test_recover_interrupted_workspace(repo):
    original = save(repo, b"old")
    replacement = save(repo, b"new")
    repo.checkout(original)
    root = repo.root / ".talos"
    path = repo.root / "file.txt"
    transition = root / "transition"
    transition.mkdir()
    path.rename(transition / "old-0")
    path.write_bytes(b"new")

    def content(rev):
        return repo.get_artifact(repo.snapshot_tree(rev)["entries"][0]["artifact_id"])[
            "content_hash"
        ]

    journal = {
        "state": {
            "HEAD": (root / "HEAD").read_text(),
            "MERGE_STATE": None,
            "MERGE_HEAD": None,
            "SEQUENCER": None,
        },
        "changes": [
            {"path": "file.txt", "before": content(original), "after": content(replacement)}
        ],
    }
    (transition / "journal.json").write_text(json.dumps(journal))
    with sqlite3.connect(root / "index.sqlite") as db:
        db.execute("DELETE FROM workspace_commit")
    (root / "HEAD").write_text(replacement)
    path.write_bytes(b"external")
    with pytest.raises(RuntimeError, match="external edit"):
        TalosRepository.open(repo.root)
    assert path.read_bytes() == b"external" and (transition / "old-0").read_bytes() == b"old"
    path.rename(repo.root / "saved")
    recovered = TalosRepository.open(repo.root)
    assert recovered.resolve_rev("HEAD") == original and path.read_bytes() == b"old"


def test_rebase_validates_before_switching_and_resumes_edits(repo):
    base = save(repo, b"base")
    repo.branch_create("exp")
    repo.checkout("exp")
    for name in ("alpha", "beta", "gamma", "delta", "epsilon", "zeta"):
        save(repo, name.encode(), name)
    repo.checkout("main")
    plan = repo.rebase_plan("main", "exp")
    plan[0]["action"] = "fixup"
    with pytest.raises(RuntimeError, match="previous pick"):
        repo.rebase("main", branch="exp", steps=plan)
    assert repo.status()["branch"] == "main"
    assert repo.resolve_rev("HEAD") == base
    plan[0], plan[1] = plan[1], plan[0]
    for step, action in zip(
        plan, ("reword", "pick", "squash", "fixup", "edit", "drop"), strict=True
    ):
        step["action"] = action
    plan[0]["message"] = "beta first"
    assert repo.rebase("main", branch="exp", steps=plan)["status"] == "edit"
    repo = TalosRepository.open(repo.root)
    repo.amend("edited")
    assert repo.resume("rebase")["status"] == "complete"
    assert repo.status()["branch"] == "exp"
    assert repo.get_snapshot("HEAD")["snapshot"]["message"] == "edited"
    assert repo.get_snapshot("HEAD^")["snapshot"]["message"] == "save alpha\n\nsave gamma"
    assert repo.get_snapshot("HEAD~2")["snapshot"]["message"] == "beta first"
    assert repo.resolve_rev("HEAD~3") == base
    assert not (repo.root / "zeta").exists()


def test_conflicted_pop_and_skipped_pick_preserve_changes(repo):
    save(repo, b"base")
    repo.branch_create("other")
    incoming = save(repo, b"upstream")
    repo.checkout("other")
    file = repo.root / "file.txt"
    file.write_bytes(b"saved")
    repo.stash_push("important")
    local = save(repo, b"local")
    with pytest.raises(RuntimeError):
        repo.stash_pop()
    assert repo.stash_list()[0]["message"] == "important"
    assert repo.cherry_pick(incoming)["status"] == "conflict"
    assert repo.resume("cherry-pick", "skip")["status"] == "complete"
    assert file.read_bytes() == b"local" and repo.resolve_rev("HEAD") == local


def test_rollback_preserves_independently_created_identical_file(repo):
    rev = save(repo, b"model")
    entry = repo.snapshot_tree(rev)["entries"][0]
    content = repo.get_artifact(entry["artifact_id"])["content_hash"]
    meta = repo.root / ".talos"
    transition = meta / "transition"
    transition.mkdir()
    (transition / "new-0").write_bytes(b"model")
    journal = {
        "state": {
            "HEAD": (meta / "HEAD").read_text(),
            "MERGE_HEAD": None,
            "MERGE_STATE": None,
            "SEQUENCER": None,
        },
        "changes": [{"path": "collision", "before": None, "after": content}],
    }
    (transition / "journal.json").write_text(json.dumps(journal))
    with sqlite3.connect(meta / "index.sqlite") as db:
        db.execute("DELETE FROM workspace_commit")
    external = repo.root / "collision"
    external.write_bytes(b"model")
    with pytest.raises(RuntimeError, match="external edit"):
        TalosRepository.open(repo.root)
    assert external.read_bytes() == b"model"
    external.rename(repo.root / "external")
    external.hardlink_to(transition / "new-0")
    assert TalosRepository.open(repo.root).resolve_rev("HEAD") == rev
    assert not external.exists()


def test_rewrite_validation_and_release_metadata(repo):
    path = repo.root / "wing.yaml"
    path.write_text("angle: 2\n")
    repo.add(["wing.yaml"])
    gates = {"passed": 3, "failed": 0, "warned": 0}
    original = repo.commit("baseline", gate_summary=gates, tags=["v1"])
    receipt_count = repo.audit_verify()["total_events"]
    path.write_text("angle: 5\n")
    repo.add(["wing.yaml"])
    with pytest.raises(RuntimeError, match="already exists"):
        repo.commit("duplicate", tags=["v1"])
    assert repo.audit_verify()["total_events"] == receipt_count
    repo.unstage()
    unchanged = repo.amend("corrected label")
    assert repo.get_snapshot(unchanged)["snapshot"]["gate_summary"] == gates
    assert repo.rewrite_info()[0]["validation_required"] is False
    repo.add(["wing.yaml"])
    updated = repo.amend("new angle")
    assert repo.rewrite_info()[0]["validation_required"] is True
    assert repo.get_snapshot(updated)["snapshot"]["gate_summary"]["passed"] == 0
    assert repo.resolve_rev("v1") == original
    repo.tag_delete("v1")
    assert repo.get_snapshot(original)["snapshot"]["tags"] == ["v1"]
    assert repo.log(original)[0]["tags"] == []
    assert repo.audit_verify()["valid"]


def test_staged_addition_removed_before_commit_and_binary_conflict(repo):
    save(repo, b"initial", "wing.step")
    new = repo.root / "notes.txt"
    new.write_text("temporary")
    repo.add(["notes.txt"])
    new.unlink()
    repo.add(["notes.txt"])
    assert not repo.status()["staged"]
    repo.branch_create("exp")
    save(repo, b"main", "wing.step")
    repo.checkout("exp")
    save(repo, b"experimental", "wing.step")
    assert repo.merge("main", strategy="squash")["status"] == "conflict"
    with pytest.raises(RuntimeError, match="pending"):
        repo.branch_delete("main", force=True)
    with pytest.raises(RuntimeError, match="ours"):
        repo.add(["."])
    repo.resolve("wing.step", "theirs")
    assert repo.merge_continue()["status"] == "squashed"
    repo.commit("combined")
    assert len(repo.get_snapshot("HEAD")["snapshot"]["parents"]) == 1
