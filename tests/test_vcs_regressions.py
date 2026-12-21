import json
import sqlite3
import struct

import pytest
from talos_ci import TalosRepository
from talos_ci.cli.main import app
from typer.testing import CliRunner


def _save(repo: TalosRepository, data: bytes, path: str = "file.txt", msg: str | None = None):
    target = repo.root / path
    target.parent.mkdir(parents=True, exist_ok=True)
    target.write_bytes(data)
    repo.add([path])
    return repo.commit(msg or f"save {path}", author="Engineer <eng@example.com>")


def _binary_stl(offset_z: float = 0.0) -> bytes:
    header = b"talos-test-stl".ljust(80, b"\x00")
    tri = struct.pack(
        "<12fH", 0.0, 0.0, 1.0, 0.0, 0.0, offset_z, 1.0, 0.0, offset_z, 0.0, 1.0, offset_z, 0
    )
    return header + struct.pack("<I", 1) + tri


def test_cli_help_exits_zero_and_global_config_lists_editor(tmp_path, monkeypatch):
    monkeypatch.setenv("TALOS_CONFIG_DIR", str(tmp_path / "cfg"))
    repo = TalosRepository.init(tmp_path / "repo")
    monkeypatch.chdir(repo.root)
    runner = CliRunner()
    cmds = ("branch", "push", "merge", "stash", "rebase", "diff", "show", "tag", "reflog", "reset", "restore")
    for cmd in cmds:
        res = runner.invoke(app, [cmd, "--help"])
        assert res.exit_code == 0 and "error: 0" not in res.output, (cmd, res.output)
    assert runner.invoke(app, ["config", "--global", "core.editor", "cat"]).exit_code == 0
    list_res = runner.invoke(app, ["config", "--global", "--list"])
    assert list_res.exit_code == 0 and "core.editor=cat" in list_res.output


def test_checkout_file_dir_swap_and_empty_dir_pruning(tmp_path):
    repo = TalosRepository.init(tmp_path)
    _save(repo, b"as-file\n", "slot")
    repo.branch_create("dir-branch")
    repo.checkout("dir-branch")
    repo.rm("slot")
    _save(repo, b"inside-dir\n", "slot/nested/item.txt")
    repo.checkout("main")
    assert (repo.root / "slot").is_file() and (repo.root / "slot").read_bytes() == b"as-file\n"
    repo.checkout("dir-branch")
    assert (repo.root / "slot/nested/item.txt").read_bytes() == b"inside-dir\n"
    repo.rm("slot/nested/item.txt")
    assert not (repo.root / "slot").exists()


def test_branch_delete_merged_into_head_ignores_stale_upstream(tmp_path):
    remote = tmp_path / "remote"
    repo = TalosRepository.init(tmp_path / "repo")
    _save(repo, b"base\n")
    repo.remote_add("origin", str(remote))
    repo.push_local_remote("origin", branch="main")
    repo.branch_create("feat")
    repo.checkout("feat")
    _save(repo, b"feat-1\n", "feat.txt")
    repo.push_local_remote("origin", branch="feat")
    repo.branch_set_upstream("feat", "origin", "feat")
    _save(repo, b"feat-2\n", "feat.txt")
    repo.checkout("main")
    repo.merge("feat")
    repo.branch_delete("feat", force=False)
    assert all(b["name"] != "feat" for b in repo.branches())


def test_text_conflict_markers_delete_modify_binary_guard_and_legacy_merge_head(tmp_path):
    repo = TalosRepository.init(tmp_path)
    _save(repo, b"line1\nshared\nline3\n", "notes.txt")
    _save(repo, _binary_stl(0.0), "wing.stl")
    repo.branch_create("side")
    repo.checkout("side")
    _save(repo, b"line1\nside-edit\nline3\n", "notes.txt")
    _save(repo, _binary_stl(2.0), "wing.stl")

    repo.checkout("main")
    _save(repo, b"line1\nmain-edit\nline3\n", "notes.txt")
    repo.rm("wing.stl")
    repo.commit("remove wing on main", author="Engineer <eng@example.com>")

    res = repo.merge("side")
    assert res["status"] == "conflict"
    marked = (repo.root / "notes.txt").read_text()
    assert "<<<<<<<" in marked and "=======" in marked and ">>>>>>>" in marked
    assert "main-edit" in marked and "side-edit" in marked

    with pytest.raises(RuntimeError, match="binary|non-mergeable|manual|ours"):
        repo.resolve("wing.stl", "manual")
    (repo.root / "wing.stl").write_bytes(_binary_stl(3.0))
    with pytest.raises(RuntimeError, match="binary|non-mergeable|resolve"):
        repo.add(["wing.stl"])

    repo.merge_abort()
    assert (repo.root / "notes.txt").read_text() == "line1\nmain-edit\nline3\n"
    assert not (repo.root / "wing.stl").exists()

    _save(repo, b"base-extra\n", "extra.txt")
    repo.branch_create("del-side")
    repo.checkout("del-side")
    repo.rm("extra.txt")
    repo.commit("drop extra", author="Engineer <eng@example.com>")
    repo.checkout("main")
    _save(repo, b"kept-extra\n", "extra.txt")
    assert repo.merge("del-side")["status"] == "conflict"
    repo.merge_abort()
    assert (repo.root / "extra.txt").read_text() == "kept-extra\n"

    side_tip = repo.resolve_rev("side")
    (repo.root / ".talos" / "MERGE_HEAD").write_text(side_tip + "\n")
    with pytest.raises(RuntimeError, match="MERGE_HEAD|pending"):
        repo.checkout("side")
    repo.merge_abort()
    assert not (repo.root / ".talos" / "MERGE_HEAD").exists()


def test_gc_roots_merge_state_during_conflicted_squash(tmp_path):
    repo = TalosRepository.init(tmp_path)
    _save(repo, b"v0\n", "doc.txt")
    repo.branch_create("feat")
    repo.checkout("feat")
    incoming = _save(repo, b"feat-unique-payload\n", "doc.txt")
    repo.checkout("main")
    _save(repo, b"main-payload\n", "doc.txt")
    repo.branch_delete("feat", force=True)

    res = repo.merge(incoming, strategy="squash")
    assert res["status"] == "conflict"
    repo.gc(prune_now=True, confirmed=True)
    assert repo.get_snapshot(incoming)["id"] == incoming
    repo.merge_abort()


def test_rebase_skip_then_squash_rejected_and_edit_allows_extra_commits(tmp_path):
    repo = TalosRepository.init(tmp_path)
    _save(repo, b"base\n", "a.txt")
    repo.branch_create("topic")
    repo.checkout("topic")
    c1 = _save(repo, b"topic-1\n", "a.txt", "c1")
    c2 = _save(repo, b"topic-2\n", "a.txt", "c2")
    repo.checkout("main")
    _save(repo, b"main-conflict\n", "a.txt", "main-c")

    repo.checkout("topic")
    steps = [{"action": "pick", "revision": c1}, {"action": "squash", "revision": c2}]
    assert repo.rebase("main", steps=steps)["status"] == "conflict"
    with pytest.raises(RuntimeError, match="squash|fixup|previous"):
        repo.resume("rebase", "skip")
    repo.resume("rebase", "abort")

    repo.checkout("main")
    repo.branch_create("edit-topic")
    repo.checkout("edit-topic")
    b_tip = _save(repo, b"edit-seed\n", "b.txt", "seed-b")
    repo.checkout("main")
    _save(repo, b"main-other\n", "other.txt", "main-other")
    repo.checkout("edit-topic")
    assert repo.rebase("main", steps=[{"action": "edit", "revision": b_tip}])["status"] == "edit"
    _save(repo, b"extra-commit-during-edit\n", "bonus.txt", "bonus commit")
    assert repo.resume("rebase", "continue")["status"] == "complete"
    assert (repo.root / "bonus.txt").read_text() == "extra-commit-during-edit\n"


def test_revert_provenance_merge_parent_and_chained_rewrites(tmp_path):
    repo = TalosRepository.init(tmp_path)
    _save(repo, b"v0\n", "f.txt", "init")
    repo.branch_create("side")
    repo.checkout("side")
    _save(repo, b"from-side\n", "side.txt", "add side")
    repo.checkout("main")
    _save(repo, b"from-main\n", "main.txt", "add main")
    merged = repo.merge("side", strategy="no-ff")["snapshot_id"]

    reverted = repo.revert(merged, mainline=1)["snapshot_id"]
    assert not (repo.root / "side.txt").exists()
    assert (repo.root / "main.txt").read_text() == "from-main\n"
    assert repo.rewrite_info(reverted) == []

    target = _save(repo, b"x1\n", "x.txt", "add x")
    nc = repo.revert(target, no_commit=True)
    assert nc["status"] == "complete" and repo.resolve_rev("HEAD") == target
    assert not (repo.root / "x.txt").exists()
    repo.reset("HEAD", mode="hard")

    _save(repo, b"x2\n", "x.txt", "edit x")
    assert repo.revert(target)["status"] == "conflict"
    repo.resume("revert", "abort")
    assert (repo.root / "x.txt").read_text() == "x2\n"

    (repo.root / "x.txt").write_text("x3\n")
    repo.add(["x.txt"])
    amended1 = repo.amend(message="content change")
    assert repo.rewrite_info(amended1)[0]["validation_required"] is True
    amended2 = repo.amend(message="message only change")
    assert any(row["validation_required"] for row in repo.rewrite_info(amended2))

    c_a = _save(repo, b"s1\n", "sq.txt", "sq-1")
    c_b = _save(repo, b"s2\n", "sq.txt", "sq-2")
    sq_done = repo.rebase(
        "HEAD~2",
        steps=[{"action": "pick", "revision": c_a}, {"action": "squash", "revision": c_b}],
    )
    sq_originals = {row["original"] for row in repo.rewrite_info(sq_done["snapshot_id"])}
    assert {c_a, c_b} <= sq_originals


def test_workspace_stl_diff_readonly_and_partial_staging(tmp_path, monkeypatch):
    repo = TalosRepository.init(tmp_path)
    _save(repo, _binary_stl(0.0), "wing.stl")
    _save(repo, b"a1\na2\n\n\n\nb1\nb2\n", "p.txt")
    _save(repo, b"one\n", "sub/drop.txt")
    _save(repo, b"two\n", "sub/keep.txt")

    chunks_dir = repo.root / ".talos" / "store" / "chunks"
    objects_dir = repo.root / ".talos" / "store" / "objects"
    before_chunks = {p.name for p in chunks_dir.rglob("*") if p.is_file()}
    before_objects = {p.name for p in objects_dir.rglob("*") if p.is_file()}

    (repo.root / "wing.stl").write_bytes(_binary_stl(5.0))
    diff_wt = repo.diff(include_heatmap=True)
    diff_head = repo.diff("HEAD", include_heatmap=True)
    wt_stl = next(f for f in diff_wt["files"] if f["path"] == "wing.stl")
    head_stl = next(f for f in diff_head["files"] if f["path"] == "wing.stl")
    assert wt_stl["mesh_diff"] and not wt_stl["mesh_diff"]["geometry_identical"]
    assert head_stl["mesh_diff"] and head_stl["mesh_diff"]["added_triangles"] > 0
    assert {p.name for p in chunks_dir.rglob("*") if p.is_file()} == before_chunks
    assert {p.name for p in objects_dir.rglob("*") if p.is_file()} == before_objects

    (repo.root / "sub" / "drop.txt").unlink()
    repo.add(["sub"])
    assert {i["path"]: i["op"] for i in repo.status()["staged"]}["sub/drop.txt"] == "delete"
    repo.unstage()

    (repo.root / "newfile.txt").write_text("hello\n")
    hunks = repo.hunks("newfile.txt")
    repo.stage_hunks("newfile.txt", [hunks[0]["id"]])
    assert {i["path"]: i["op"] for i in repo.status()["staged"]}["newfile.txt"] == "add"
    repo.unstage()
    (repo.root / "newfile.txt").unlink()

    (repo.root / "p.txt").write_text("A1\na2\n\n\n\nB1\nb2\n")
    (repo.root / "q.txt").write_text("q-new\n")
    monkeypatch.chdir(repo.root)
    res = CliRunner().invoke(app, ["add", "-p", "p.txt", "q.txt"], input="y\ns\nq\n")
    assert res.exit_code == 0, res.output
    staged_paths = {item["path"] for item in repo.status()["staged"]}
    assert "p.txt" in staged_paths and "q.txt" not in staged_paths


def test_stash_rm_cached_show_patch_3way_merge_and_dropped_gc(tmp_path):
    repo = TalosRepository.init(tmp_path)
    _save(repo, b"line1\nline2\nline3\nline4\nline5\n", "m.txt")
    _save(repo, b"keep\n", "r.txt")

    (repo.root / "r.txt").write_text("dirty\n")
    repo.reset("HEAD", mode="hard")
    assert repo.stash_list() == []
    assert any(row["reference"] == "refs/recovery/reset" for row in repo.reflog(all=True))

    repo.rm("r.txt", cached=True)
    repo.stash_push("after-rm-cached")
    assert (repo.root / "r.txt").read_text() == "keep\n"
    repo.stash_pop(0, index=True)
    assert any(i["path"] == "r.txt" and i["op"] == "delete" for i in repo.status()["staged"])
    repo.reset("HEAD", mode="hard")

    (repo.root / "m.txt").write_text("LINE1\nline2\nline3\nline4\nline5\n")
    repo.stash_push("top-edit")
    stash_id = repo.stash_list()[0]["id"]
    shown = repo.stash_show(0)
    assert any("LINE1" in (f.get("patch") or "") for f in shown["files"]) and shown["stat"]
    _save(repo, b"line1\nline2\nline3\nline4\nLINE5\n", "m.txt")
    repo.stash_apply(0)
    assert (repo.root / "m.txt").read_text() == "LINE1\nline2\nline3\nline4\nLINE5\n"

    repo.stash_drop(0)
    assert repo.stash_list() == []
    repo.gc()
    with sqlite3.connect(repo.root / ".talos" / "index.sqlite") as conn:
        row = conn.execute("SELECT id, dropped_at FROM stashes WHERE id = ?", (stash_id,)).fetchone()
        assert row is not None and row[1] is not None


def test_log_filters_show_guards_rm_and_clone_file_dest(tmp_path, monkeypatch):
    repo = TalosRepository.init(tmp_path / "repo")
    (repo.root / "dir").mkdir()
    (repo.root / "dir" / "a.txt").write_text("alpha\n")
    repo.add(["dir/a.txt"])
    repo.commit("alpha feat", author="Alice <alice@example.com>")
    repo.rm("dir/a.txt")
    assert not (repo.root / "dir" / "a.txt").exists()
    s2 = repo.commit("remove alpha", author="Bob <bob@example.com>")
    _save(repo, b"beta\n", "dir/b.txt", "beta feat")

    assert len(repo.log(author="Bob")) == 1
    assert len(repo.log(grep="beta")) == 1
    assert any(entry["id"] == s2 for entry in repo.log(paths=["dir/a.txt"]))
    assert len(repo.log(paths=["dir"])) == 3

    monkeypatch.chdir(repo.root)
    runner = CliRunner()
    out_file = tmp_path / "exported.txt"
    ok = runner.invoke(app, ["show", "HEAD:dir/b.txt", "--out", str(out_file)])
    assert ok.exit_code == 0 and out_file.read_bytes() == b"beta\n"
    assert runner.invoke(app, ["show", "HEAD", "--out", str(tmp_path / "nope.txt")]).exit_code != 0

    remote_dir = tmp_path / "remote"
    repo.remote_add("origin", str(remote_dir))
    repo.push_local_remote("origin", branch="main")
    blocker = tmp_path / "existing-file"
    blocker.write_text("occupying path\n")
    with pytest.raises(RuntimeError, match="directory|exists|file"):
        TalosRepository.clone_local_remote(str(remote_dir), blocker)
    assert json.loads(runner.invoke(app, ["diff", "HEAD~1", "HEAD", "--json"]).output)["files"]
