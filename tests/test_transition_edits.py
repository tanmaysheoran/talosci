import errno
import os
import random
import subprocess
import sys
import time

import pytest
from talos_ci import TalosRepository

pytestmark = pytest.mark.skipif(os.name != "posix", reason="requires FIFOs and POSIX modes")

LARGE = 256 * 1024
SMALL = 32 * 1024
CHECKOUT = """
import sys
from talos_ci import TalosRepository
TalosRepository.open(sys.argv[1]).checkout(sys.argv[2])
"""


def content(seed, size=LARGE):
    return random.Random(seed).randbytes(size)


def commit(repo, files, message):
    for name, data in files.items():
        (repo.root / name).write_bytes(data)
    repo.add(["."])
    return repo.commit(message, author="Engineer")


@pytest.fixture
def site(tmp_path):
    repo = TalosRepository.init(tmp_path / "work")
    first = {"a.bin": content(1), "keep.bin": content(2), "z.bin": content(3, SMALL)}
    old = commit(repo, first, "old")
    repo.branch_create("old")
    new ={"a.bin": content(11), "gone.bin": content(12), "z.bin": content(13, SMALL)}
    main = commit(repo, new, "main")
    return repo, old, main


def overwrite_keeping_stat(path, data):
    before = path.stat()
    with path.open("r+b") as file:
        file.write(data)
    os.utime(path, ns=(before.st_atime_ns, before.st_mtime_ns))
    after = path.stat()
    assert (after.st_size, after.st_mtime_ns) == (before.st_size, before.st_mtime_ns)


def paused_checkout(repo, target, held):
    entries = {e["path"]: e for e in repo.snapshot_tree(target)["entries"]}
    digest = repo.get_artifact(entries["z.bin"]["artifact_id"])["content_hash"]
    (chunk,) = (repo.root / ".talos/store/chunks").rglob(f"{digest}.chk")
    chunk.rename(held)
    os.mkfifo(chunk)
    child = subprocess.Popen(
        [sys.executable, "-c", CHECKOUT, str(repo.root), target],
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
    )
    deadline = time.monotonic() + 60
    while True:
        try:
            pipe = os.open(chunk, os.O_WRONLY | os.O_NONBLOCK)
            break
        except OSError as error:
            waiting = child.poll() is None and time.monotonic() < deadline
            if error.errno != errno.ENXIO or not waiting:
                child.kill()
                _, stderr = child.communicate()
                raise AssertionError(stderr.decode()) from error
            time.sleep(0.01)
    os.set_blocking(pipe, True)
    held.rename(chunk)
    return child, pipe, chunk.read_bytes()


def assert_main(repo, main, edited=()):
    for _ in range(2):
        reopened = TalosRepository.open(repo.root)
        assert reopened.status()["branch"] == "main"
        assert reopened.resolve_rev("HEAD") == main
        assert reopened.audit_verify()["valid"]
    assert not (repo.root / ".talos/transition").exists()
    for entry in repo.snapshot_tree(main)["entries"]:
        if entry["path"] not in edited:
            expected = repo.read_snapshot_file(main, entry["path"])
            assert (repo.root / entry["path"]).read_bytes() == expected


@pytest.mark.parametrize("name", ["a.bin", "gone.bin"])
def test_external_writer_wins_over_a_prepared_switch(site, tmp_path, name):
    repo, old, main = site
    child, pipe, chunk = paused_checkout(repo, "old", tmp_path / "held")
    edit = content(99)
    overwrite_keeping_stat(repo.root / name, edit)
    os.write(pipe, chunk)
    os.close(pipe)
    _, stderr = child.communicate(timeout=60)
    assert child.returncode != 0
    assert f"workspace changed at {name}" in stderr.decode()
    assert (repo.root / name).read_bytes() == edit
    assert_main(repo, main, {name})
    (repo.root / name).write_bytes(repo.read_snapshot_file(main, name))
    repo.checkout("old")
    assert repo.resolve_rev("HEAD") == old
    assert (repo.root / "a.bin").read_bytes() == content(1)


def test_killed_preparation_leaves_the_workspace_and_ref(site, tmp_path):
    repo, _, main = site
    child, pipe, _ = paused_checkout(repo, "old", tmp_path / "held")
    edit = content(98)
    overwrite_keeping_stat(repo.root / "a.bin", edit)
    child.kill()
    child.communicate(timeout=60)
    os.close(pipe)
    assert (repo.root / ".talos/transition/journal.json").exists()
    assert_main(repo, main, {"a.bin"})
    assert (repo.root / "a.bin").read_bytes() == edit


@pytest.mark.parametrize("name", ["a.bin", "gone.bin", "keep.bin"])
def test_hidden_edit_stops_checkout_and_pull_integration(site, name):
    repo, old, main = site
    repo.checkout("old")
    repo.branch_create("tip", main)
    repo.checkout("main")
    file = repo.root / name
    edit = content(97)
    overwrite_keeping_stat(file, edit)
    assert not repo.status()["modified"]
    with pytest.raises(RuntimeError, match=name):
        repo.checkout("old")
    assert file.read_bytes() == edit
    assert_main(repo, main, {name})

    file.write_bytes(repo.read_snapshot_file(main, name))
    repo.checkout("old")
    behind = repo.root / "a.bin"
    overwrite_keeping_stat(behind, edit)
    with pytest.raises(RuntimeError, match="a.bin"):
        repo.integrate_fast_forward("old", main)
    assert behind.read_bytes() == edit
    assert repo.resolve_rev("HEAD") == repo.resolve_rev("old") == old
    behind.write_bytes(content(1))
    repo.integrate_fast_forward("old", main)
    assert repo.resolve_rev("old") == main
    assert behind.read_bytes() == content(11)
    assert repo.audit_verify()["valid"]


def test_visible_edits_and_forced_switches_keep_their_contract(site):
    repo, old, main = site
    file = repo.root / "a.bin"
    file.write_bytes(b"visible")
    with pytest.raises(RuntimeError, match="uncommitted changes"):
        repo.checkout("old")
    assert file.read_bytes() == b"visible"
    assert_main(repo, main, {"a.bin"})
    repo.checkout("old", force=True)
    assert repo.resolve_rev("HEAD") == old
    assert file.read_bytes() == content(1)
    assert not (repo.root / "gone.bin").exists()
    status = repo.status()
    assert not (status["modified"] or status["deleted"] or status["untracked"])
