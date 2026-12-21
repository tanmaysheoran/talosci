import shutil
import subprocess

import pytest
from talos_ci import TalosRepository
from talos_ci.cli.main import app
from typer.testing import CliRunner


@pytest.mark.skipif(not shutil.which("git"), reason="test-only Git comparison")
def test_cli_matches_git_for_text_changes(tmp_path, monkeypatch):
    root = tmp_path / "talos"
    other = tmp_path / "git"
    other.mkdir()
    TalosRepository.init(root)
    monkeypatch.chdir(root)
    runner = CliRunner()

    def run(*args):
        result = runner.invoke(app, list(args))
        assert result.exit_code == 0, (result.output, result.exception)
        return result.output

    def git(*args):
        return subprocess.check_output(
            ["git", "-c", "user.name=Test", "-c", "user.email=test@example.org", *args], cwd=other
        )

    git("init", "-q", "-b", "main")
    for text in ("base", "second"):
        for repo in [root, other]:
            (repo / "file.txt").write_text(text)
        for args in [("add", "file.txt"), ("commit", "-m", text)]:
            run(*args)
            git(*args)
    for args in [
        ("reset", "--soft", "HEAD~1"),
        ("reset", "--mixed", "HEAD"),
        ("restore", "file.txt"),
    ]:
        run(*args)
        git(*args)
        assert (root / "file.txt").read_bytes() == (other / "file.txt").read_bytes()
        for flags in [[], ["--staged"]]:
            assert run("diff", *flags, "--name-only").encode() == git("diff", *flags, "--name-only")

    def both(*args):
        run(*args)
        git(*args)
        for name in ("file.txt", "local.txt", "upstream.txt", "extra.txt"):
            left, right = root / name, other / name
            assert left.exists() == right.exists(), (args, name)
            if left.exists():
                assert left.read_bytes() == right.read_bytes()

    def write(name, value):
        for location in (root, other):
            (location / name).write_text(value)

    def save(name, value):
        write(name, value)
        both("add", name)
        both("commit", "-m", value)

    repo = TalosRepository.open(root)
    both("switch", "-c", "experiment")
    save("local.txt", "feature one")
    save("extra.txt", "feature two")
    write("file.txt", "uncommitted")
    both("stash", "push", "-m", "notes")
    both("switch", "main")
    save("upstream.txt", "upstream")
    write("local.txt", "untracked collision")
    assert runner.invoke(app, ["switch", "experiment"]).exit_code != 0
    with pytest.raises(subprocess.CalledProcessError):
        git("switch", "experiment")
    for location in (root, other):
        collision = location / "local.txt"
        assert collision.read_text() == "untracked collision"
        collision.unlink()
    both("switch", "experiment")
    both("rebase", "main")
    for rev in ("HEAD", "HEAD^", "HEAD~2"):
        assert (
            repo.get_snapshot(rev)["snapshot"]["message"]
            == git("show", "-s", "--format=%s", rev).decode().strip()
        )
    both("stash", "pop")
    both("restore", "file.txt")
    both("switch", "main")
    both("merge", "--no-ff", "experiment")
    assert repo.resolve_rev("HEAD^2") == repo.resolve_rev("experiment")
    assert git("rev-parse", "HEAD^2") == git("rev-parse", "experiment")
    assert len(repo.get_snapshot("HEAD")["snapshot"]["parents"]) == 2
    run("revert", "experiment")
    git("revert", "--no-edit", "experiment")
    assert not (root / "extra.txt").exists() and not (other / "extra.txt").exists()
    assert (root / "local.txt").read_bytes() == (other / "local.txt").read_bytes()


@pytest.mark.skipif(not shutil.which("git"), reason="test-only Git comparison")
def test_cli_matches_git_for_staging_stash_merge_and_history(tmp_path, monkeypatch):
    root = tmp_path / "talos"
    other = tmp_path / "git"
    other.mkdir()
    TalosRepository.init(root)
    monkeypatch.chdir(root)
    runner = CliRunner()

    def run(*args):
        res = runner.invoke(app, list(args))
        assert res.exit_code == 0, (args, res.output, res.exception)
        return res.output

    def git(*args):
        return subprocess.check_output(
            ["git", "-c", "user.name=Test", "-c", "user.email=test@example.org", *args],
            cwd=other,
            stderr=subprocess.STDOUT,
        )

    def write(rel, text):
        for base in (root, other):
            p = base / rel
            p.parent.mkdir(parents=True, exist_ok=True)
            p.write_text(text)

    def sync_check(paths):
        for rel in paths:
            left, right = root / rel, other / rel
            assert left.exists() == right.exists(), rel
            if left.exists():
                assert left.read_bytes() == right.read_bytes(), rel

    git("init", "-q", "-b", "main")
    write("a.txt", "v1\n")
    write("b.txt", "b1\n")
    for args in (("add", "-A"), ("commit", "-m", "init")):
        run(*args)
        git(*args)

    write("a.txt", "v2\n")
    write("untracked.txt", "u1\n")
    run("add", "-u")
    git("add", "-u")
    assert run("diff", "--staged", "--name-only").encode() == git("diff", "--staged", "--name-only")
    run("commit", "-m", "update a")
    git("commit", "-m", "update a")
    assert (root / "untracked.txt").exists() and (other / "untracked.txt").exists()
    (root / "untracked.txt").unlink()
    (other / "untracked.txt").unlink()

    run("restore", "--source", "HEAD~1", "--staged", "a.txt")
    git("restore", "--source", "HEAD~1", "--staged", "a.txt")
    assert run("diff", "--staged", "--name-only").encode() == git("diff", "--staged", "--name-only")
    run("reset", "--hard", "HEAD")
    git("reset", "--hard", "HEAD")
    sync_check(["a.txt", "b.txt"])

    run("mv", "b.txt", "b_moved.txt")
    git("mv", "b.txt", "b_moved.txt")
    run("commit", "-m", "move b")
    git("commit", "-m", "move b")
    sync_check(["b.txt", "b_moved.txt"])

    run("rm", "--cached", "b_moved.txt")
    git("rm", "--cached", "b_moved.txt")
    assert (root / "b_moved.txt").exists() and (other / "b_moved.txt").exists()
    run("reset", "--hard", "HEAD")
    git("reset", "--hard", "HEAD")
    run("rm", "b_moved.txt")
    git("rm", "b_moved.txt")
    run("commit", "-m", "remove b")
    git("commit", "-m", "remove b")
    sync_check(["b_moved.txt"])

    write("a.txt", "staged-val\n")
    run("add", "a.txt")
    git("add", "a.txt")
    write("a.txt", "worktree-val\n")
    write("extra.txt", "untracked-stash\n")
    run("stash", "push", "-u", "-m", "split")
    git("stash", "push", "-u", "-m", "split")
    sync_check(["a.txt", "extra.txt"])
    run("stash", "apply", "--index")
    git("stash", "apply", "--index")
    sync_check(["a.txt", "extra.txt"])
    assert run("diff", "--staged", "--name-only").encode() == git("diff", "--staged", "--name-only")
    run("reset", "--hard", "HEAD")
    git("reset", "--hard", "HEAD")
    (root / "extra.txt").unlink()
    (other / "extra.txt").unlink()

    run("switch", "-c", "side")
    git("switch", "-c", "side")
    write("a.txt", "side-line\n")
    run("add", "a.txt")
    git("add", "a.txt")
    run("commit", "-m", "side edit")
    git("commit", "-m", "side edit")
    write("pick.txt", "picked\n")
    run("add", "pick.txt")
    git("add", "pick.txt")
    run("commit", "-m", "pickable")
    git("commit", "-m", "pickable")

    run("switch", "main")
    git("switch", "main")
    write("a.txt", "main-line\n")
    run("add", "a.txt")
    git("add", "a.txt")
    run("commit", "-m", "main edit")
    git("commit", "-m", "main edit")

    assert runner.invoke(app, ["merge", "side"]).exit_code != 0
    with pytest.raises(subprocess.CalledProcessError):
        git("merge", "side")
    run("merge", "--abort")
    git("merge", "--abort")
    sync_check(["a.txt", "pick.txt"])

    run("cherry-pick", "side")
    git("cherry-pick", "side")
    sync_check(["a.txt", "pick.txt"])

    assert runner.invoke(app, ["branch", "-d", "side"]).exit_code != 0
    with pytest.raises(subprocess.CalledProcessError):
        git("branch", "-d", "side")
    run("branch", "-D", "side")
    git("branch", "-D", "side")

    repo = TalosRepository.open(root)
    git_log_count = len(git("log", "--format=%H", "--", "pick.txt").decode().splitlines())
    assert len(repo.log(paths=["pick.txt"])) == git_log_count
