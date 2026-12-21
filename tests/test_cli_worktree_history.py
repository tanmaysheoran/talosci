import json
import os
import sqlite3
import stat
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor

import pytest
from talos_ci import TalosRepository


def cli(root, *args, code=0, env=None):
    result = subprocess.run(
        [sys.executable, "-m", "talos_ci.cli.main", *args],
        cwd=root,
        check=False,
        env={**os.environ, "TALOS_NO_UPDATE_CHECK": "1", **(env or {})},
        capture_output=True,
        text=True,
        timeout=40,
    )
    assert result.returncode == code, result.stdout + result.stderr
    return result


def data(root, *args, code=0, env=None):
    return json.loads(cli(root, *args, code=code, env=env).stdout)


@pytest.fixture
def root(tmp_path):
    return TalosRepository.init(tmp_path / "primary", offline=True).root


def save(root, file, text, author="Engineer"):
    path = root / file
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text)
    repo = TalosRepository.open(root)
    repo.add([file])
    return repo.commit(file, author=author)


def test_linked_worktrees_share_verified_store_and_keep_independent_staging(root):
    base = save(root, "model.txt", "base\n")
    repo = TalosRepository.open(root)
    repo.branch_create("trial")
    linked = root.parent / "trial"
    data(root, "worktree", "add", str(linked), "trial", "--json")
    assert len(data(linked, "worktree", "list", "--json")) == 2
    assert not (linked / ".talos" / "store").exists()
    assert (linked / "model.txt").read_text() == "base\n"
    assert "checked out" in cli(root, "checkout", "trial", code=1).stderr
    (root / "model.txt").write_text("main edit\n")
    (linked / "model.txt").write_text("trial edit\n")
    with ThreadPoolExecutor(max_workers=2) as pool:
        primary = pool.submit(cli, root, "add", "model.txt")
        trial = pool.submit(cli, linked, "add", "model.txt")
        primary.result()
        trial.result()
    first = data(root, "status", "--json")
    second = data(linked, "status", "--json")
    a = first["staged"][0]["artifact_id"]
    b = second["staged"][0]["artifact_id"]
    assert a != b
    assert first["head_snapshot"] == second["head_snapshot"] == base
    repo.gc()
    linked_repo = TalosRepository.open(linked)
    assert linked_repo.read_artifact(a) == b"main edit\n"
    assert repo.read_artifact(b) == b"trial edit\n"
    first_tip = repo.commit("main edit")
    second_tip = linked_repo.commit("trial edit")
    with ThreadPoolExecutor(max_workers=2) as pool:
        a_checkout = pool.submit(cli, root, "checkout", base)
        b_checkout = pool.submit(cli, linked, "checkout", second_tip)
        a_checkout.result()
        b_checkout.result()
    assert (root / "model.txt").read_text() == "base\n"
    assert (linked / "model.txt").read_text() == "trial edit\n"
    assert TalosRepository.open(linked).resolve_rev("main") == first_tip
    cli(root, "worktree", "remove", str(linked))
    assert (linked / "model.txt").exists() and not (linked / ".talos").exists()


def test_linked_transaction_recovers_its_own_marker(root):
    base = save(root, "model.txt", "base\n")
    replacement = save(root, "model.txt", "replacement\n")
    repo = TalosRepository.open(root)
    repo.branch_create("trial", base)
    linked = root.parent / "trial"
    cli(root, "worktree", "add", str(linked), "trial")
    control = linked / ".talos"
    journal = control / "transition"
    journal.mkdir()
    path = linked / "model.txt"
    path.rename(journal / "old-0")
    (journal / "new-0").write_text("replacement\n")
    path.hardlink_to(journal / "new-0")

    def content(rev):
        entry = repo.snapshot_tree(rev)["entries"][0]
        return repo.get_artifact(entry["artifact_id"])["content_hash"]

    (journal / "journal.json").write_text(
        json.dumps(
            {
                "state": {"HEAD": (control / "HEAD").read_text()},
                "changes": [
                    {"path": "model.txt", "before": content(base), "after": content(replacement)}
                ],
            }
        )
    )
    (control / "HEAD").write_text(replacement)
    with sqlite3.connect(root / ".talos" / "index.sqlite") as db:
        db.execute("DELETE FROM workspace_commit_wt1")
    assert data(linked, "status", "--json")["head_snapshot"] == base
    assert path.read_text() == "base\n"
    assert repo.resolve_rev("HEAD") == replacement
    assert (root / "model.txt").read_text() == "replacement\n"


def test_blame_parameter_history_and_historical_grep(root):
    before = save(root, "setup.yaml", "suspension:\n  travel: 3\n", "Original")
    repo = TalosRepository.open(root)
    cli(root, "mv", "setup.yaml", "setup-renamed.yaml")
    renamed = repo.commit("rename", author="Mover")
    replacement = save(root, "setup-renamed.yaml", "suspension:\n  travel: 4\n", "Replacement")
    blame = data(root, "blame", "setup-renamed.yaml", "--rev", renamed, "--json")
    assert (blame["snapshot_id"], blame["path"], blame["author"]) == (
        before,
        "setup.yaml",
        "Original",
    )
    latest = data(root, "blame", "setup-renamed.yaml", "--json")
    assert (latest["snapshot_id"], latest["author"]) == (replacement, "Replacement")
    [change] = data(
        root,
        "parameter-history",
        "setup-renamed.yaml",
        "suspension.travel",
        "--rev",
        f"{before}..{replacement}",
        "--json",
    )
    assert (change["old_value"], change["new_value"], change["author"]) == (3, 4, "Replacement")
    [match] = data(root, "grep", "travel: 3", f"{before}..{replacement}", "--json")
    assert match == {
        "snapshot_id": renamed,
        "path": "setup-renamed.yaml",
        "line_number": 2,
        "line": "  travel: 3",
    }


def test_nested_ignore_negation_and_anchors(root):
    (root / ".talosignore").write_text("*.cache\n/scratch/\n")
    (root / "test").mkdir()
    (root / "test" / ".talosignore").write_text("!keep.cache\n*.tmp\n!reinclude/kept.tmp\n")
    for file in [
        "root.cache",
        "test/lost.cache",
        "test/keep.cache",
        "test/x.tmp",
        "scratch/result.txt",
        "test/scratch/result.txt",
        "test/reinclude/kept.tmp",
    ]:
        path = root / file
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text("fixture")
    cli(root, "add", ".")
    staged = {row["path"] for row in data(root, "status", "--json")["staged"]}
    assert staged == {
        ".talosignore",
        "test/.talosignore",
        "test/keep.cache",
        "test/reinclude/kept.tmp",
        "test/scratch/result.txt",
    }


def test_sparse_checkout_preserves_tracked_absences(root):
    repo = TalosRepository.open(root)
    repo.add([".talosignore"])
    repo.commit("track ignore rules")
    save(root, "assembly/wing.txt", "wing")
    save(root, "studies/cfd.txt", "cfd")
    repo.branch_create("experiment")
    save(root, "studies/cfd.txt", "new CFD")
    cli(root, "sparse-checkout", "set", "assembly", ".talosignore")
    cli(root, "checkout", "experiment")
    excluded = root / "studies" / "cfd.txt"
    assert not excluded.exists()
    cli(root, "add", ".")
    cli(root, "add", "studies/cfd.txt")
    status = data(root, "status", "--json")
    assert status["sparse_excluded"] == ["studies/cfd.txt"]
    assert status["deleted"] == status["staged"] == []
    assert repo.read_snapshot_file("HEAD", "studies/cfd.txt") == b"cfd"
    cli(root, "restore", "studies/cfd.txt")
    assert excluded.read_text() == "cfd"
    cli(root, "checkout", "main")
    assert not excluded.exists()
    cli(root, "sparse-checkout", "disable")
    assert excluded.read_text() == "new CFD"


@pytest.mark.skipif(os.name != "posix", reason="POSIX executable bits and symlinks")
def test_checkout_restores_executable_and_relative_link_without_dereference(root):
    base = save(root, "solver.sh", "#!/bin/sh\nexit 0\n")
    repo = TalosRepository.open(root)
    solver = root / "solver.sh"
    solver.chmod(0o755)
    assert data(root, "status", "--json")["modified"] == ["solver.sh"]
    (root / "studies").mkdir()
    link = root / "studies" / "solver"
    link.symlink_to("../solver.sh")
    dangling = root / "pending"
    dangling.symlink_to("future.txt")
    cli(root, "add", "solver.sh", "studies", "pending")
    executable = repo.commit("modes")
    assert repo.read_snapshot_file(executable, "studies/solver") == b"../solver.sh"
    cli(root, "checkout", base)
    assert not solver.stat().st_mode & stat.S_IXUSR
    assert not link.is_symlink() and not dangling.is_symlink()
    cli(root, "checkout", executable)
    assert solver.stat().st_mode & stat.S_IXUSR
    assert os.readlink(link) == "../solver.sh"
    assert os.readlink(dangling) == "future.txt"
    (root / "escaping").symlink_to("../outside")
    assert "unsafe symbolic link" in cli(root, "add", "escaping", code=1).stderr
    (root / "absolute").symlink_to(solver)
    assert "unsafe symbolic link" in cli(root, "add", "absolute", code=1).stderr
    assert data(root, "status", "--json")["modified"] == []


def test_bisect_resumes_probes_and_honors_total_budget(root):
    history = [save(root, "metric.txt", str(i)) for i in range(9)]
    start = data(root, "bisect", "start", history[0], history[-1], "--max-runs", "3")
    assert start["runs"] == 0
    probe = (
        "import sys; from pathlib import Path; "
        "metric = int(Path('metric.txt').read_text()); "
        "Path('probe-output').write_text('private'); sys.exit(int(metric >= 5))"
    )
    partial = data(root, "bisect", "run", "--steps", "1", "--", sys.executable, "-c", probe)
    assert partial["runs"] == 1 and partial["status"] == "active"
    assert data(root, "bisect", "status") == partial
    complete = data(root, "bisect", "run")
    assert complete["first_bad"] == history[5] and complete["runs"] == 3
    assert (root / "metric.txt").read_text() == "8"
    assert not (root / "probe-output").exists()
    cli(root, "bisect", "reset")
    data(root, "bisect", "start", history[0], history[-1], "--max-runs", "1")
    short = data(root, "bisect", "run", "--", sys.executable, "-c", probe, code=2)
    assert short["status"] == "exhausted" and short["runs"] == 1


def test_bisect_interruption_never_counts_as_passing_or_failing(root):
    history = [save(root, "metric.txt", str(i)) for i in range(4)]
    data(root, "bisect", "start", history[0], history[-1], "--max-runs", "3")
    probe = (
        "import os, sys; from pathlib import Path; "
        "sys.exit(9 if os.getenv('SIMULATOR_UNAVAILABLE') else int(int(Path('metric.txt').read_text()) >= 2))"
    )
    cli(
        root,
        "bisect",
        "run",
        "--",
        sys.executable,
        "-c",
        probe,
        env={"SIMULATOR_UNAVAILABLE": "1"},
        code=1,
    )
    status = data(root, "bisect", "status")
    assert status["runs"] == 1 and status["pending"] == history[1] and not status["results"]
    result = data(root, "bisect", "run")
    assert result["first_bad"] == history[2] and result["runs"] == 3


def diamond(root, conflicting=False):
    base = save(root, "shared.txt", "base\n")
    repo = TalosRepository.open(root)
    repo.branch_create("topic")
    repo.branch_create("side")
    repo.checkout("topic")
    left = save(root, "shared.txt" if conflicting else "left.txt", "left\n")
    repo.checkout("side")
    right = save(root, "right.txt", "right\n")
    repo.checkout("topic")
    merged = repo.merge("side")["snapshot_id"]
    repo.checkout("main")
    onto = save(root, "shared.txt" if conflicting else "onto.txt", "onto\n")
    repo.checkout("topic")
    return base, left, right, merged, onto


def test_merge_preserving_rebase_replays_a_diamond(root):
    _, left, right, merged, onto = diamond(root)
    repo = TalosRepository.open(root)
    result = data(root, "rebase", "--rebase-merges", "main", "--json")
    assert result["status"] == "complete"
    tip = result["snapshot_id"]
    assert tip != merged and repo.resolve_rev("topic") == tip
    first, second = repo.get_snapshot(tip)["snapshot"]["parents"]
    assert repo.get_snapshot(first)["snapshot"]["parents"] == [onto]
    assert repo.get_snapshot(second)["snapshot"]["parents"] == [onto]
    assert repo.rewrite_info(first)[0]["original"] == left
    assert repo.rewrite_info(second)[0]["original"] == right
    assert {p.name for p in root.glob("*.txt")} == {
        "left.txt",
        "right.txt",
        "onto.txt",
        "shared.txt",
    }


def test_merge_preserving_rebase_abort_restores_the_original_graph(root):
    _, left, right, merged, _ = diamond(root, conflicting=True)
    result = data(root, "rebase", "--rebase-merges", "main", "--json", code=1)
    assert result["status"] == "conflict"
    repo = TalosRepository.open(root)
    assert repo.resolve_rev("topic") == merged
    assert repo.status()["branch"] is None
    (root / "new-untracked.txt").write_text("keep")
    assert data(root, "rebase", "--abort", "--json")["snapshot_id"] == merged
    assert repo.resolve_rev("HEAD") == repo.resolve_rev("topic") == merged
    assert repo.get_snapshot(merged)["snapshot"]["parents"] == [left, right]
    assert (root / "shared.txt").read_text() == "left\n"
    assert (root / "new-untracked.txt").read_text() == "keep"
