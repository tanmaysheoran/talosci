import ctypes
import os
import shutil
import struct
import sys

import pytest
from talos_ci import TalosRepository

IN_CLOSE_NOWRITE = 0x10
IN_OPEN = 0x20


@pytest.fixture
def repo(tmp_path):
    return TalosRepository.init(tmp_path / "work")


def write(repo, path, text):
    target = repo.root / path
    target.parent.mkdir(parents=True, exist_ok=True)
    target.write_text(text)


def staged(repo):
    return {row["path"]: row["op"] for row in repo.status()["staged"]}


def directory_opens(directory, action):
    libc = ctypes.CDLL(None, use_errno=True)
    fd = libc.inotify_init1(os.O_NONBLOCK | os.O_CLOEXEC)
    assert fd >= 0, os.strerror(ctypes.get_errno())
    try:
        watch = libc.inotify_add_watch(fd, os.fsencode(directory), IN_OPEN | IN_CLOSE_NOWRITE)
        assert watch >= 0, os.strerror(ctypes.get_errno())
        action()
        try:
            events = os.read(fd, 65536)
        except BlockingIOError:
            return 0
    finally:
        os.close(fd)
    opens = offset = 0
    while offset < len(events):
        _, mask, _, length = struct.unpack_from("iIII", events, offset)
        opens += bool(mask & IN_OPEN and length == 0)
        offset += struct.calcsize("iIII") + length
    return opens


@pytest.mark.skipif(sys.platform != "linux", reason="inotify counts directory opens")
def test_directory_inputs_share_one_workspace_walk(repo):
    for run in range(4):
        write(repo, f"run{run}/a.txt", f"run {run}")
        write(repo, f"run{run}/deep/b.txt", f"deep {run}")
    write(repo, "gone/a.txt", "tracked")
    unrelated = repo.root / "unrelated"
    unrelated.mkdir()
    repo.add(["."])
    repo.commit("base")
    shutil.rmtree(repo.root / "gone")

    def opens(*paths):
        return directory_opens(unrelated, lambda: repo.add(list(paths)))

    explicit = opens("run0/a.txt")
    assert opens("run0/a.txt", "run1/a.txt", "run2/deep/b.txt") == explicit
    assert opens("gone") == explicit
    single = opens("run0")
    assert single == explicit + 1
    assert opens("run0", "run1", "run2", "run3") == single
    assert opens("run0/deep", "run0", "run0", "run1/deep", "run1") == single
    assert opens(".", "run0", ".", "run1/a.txt") == single
    assert staged(repo) == {"gone/a.txt": "delete"}


@pytest.mark.parametrize(
    ("inputs", "expected"),
    [
        (["run"], ["run/a", "run/a-b", "run/a.d/y", "run/b/x", "run/b/z/w"]),
        (["run/b/z", "run/b", "run/b"], ["run/b/x", "run/b/z/w"]),
        (["run/b", "run/a.d"], ["run/a.d/y", "run/b/x", "run/b/z/w"]),
        (["run/b/z", "run-extra", "run.txt"], ["run-extra/c", "run.txt", "run/b/z/w"]),
        (
            ["run", "run/b", "run-extra", "run/a"],
            ["run-extra/c", "run/a", "run/a-b", "run/a.d/y", "run/b/x", "run/b/z/w"],
        ),
        (
            ["run/b", "."],
            [
                ".talosignore",
                "run-extra/c",
                "run.txt",
                "run/a",
                "run/a-b",
                "run/a.d/y",
                "run/b/x",
                "run/b/z/w",
            ],
        ),
    ],
)
def test_overlapping_inputs_select_a_sorted_union(repo, inputs, expected):
    for path in (
        "run/a",
        "run/a-b",
        "run/a.d/y",
        "run/b/x",
        "run/b/z/w",
        "run-extra/c",
        "run.txt",
    ):
        write(repo, path, f"content of {path}")
    assert [row["path"] for row in repo.add(inputs)] == expected
    assert staged(repo) == dict.fromkeys(expected, "add")


def test_shared_walk_keeps_tracked_ignored_deleted_and_staged_paths(repo):
    write(repo, "models/data.dat", "old")
    write(repo, "models/deleted.txt", "old")
    write(repo, "gone/deep/part.txt", "old")
    repo.add(["."])
    repo.commit("base")
    write(repo, "models/deep/pending.dat", "old")
    write(repo, "models/deep/discarded.dat", "old")
    repo.add(["models"])

    write(repo, ".talosignore", "*.dat\n")
    write(repo, "models/data.dat", "changed")
    write(repo, "models/deep/pending.dat", "changed")
    write(repo, "models/deep/ignored.dat", "untracked")
    write(repo, "models/.git/config", "private")
    (repo.root / "models/deleted.txt").unlink()
    (repo.root / "models/deep/discarded.dat").unlink()
    shutil.rmtree(repo.root / "gone")

    repo.add(["models/deep", "gone", "models", "gone/deep"])
    assert staged(repo) == {
        "gone/deep/part.txt": "delete",
        "models/data.dat": "modify",
        "models/deep/pending.dat": "add",
        "models/deleted.txt": "delete",
    }
    tip = repo.commit("update")
    assert repo.read_snapshot_file(tip, "models/data.dat") == b"changed"
    assert repo.read_snapshot_file(tip, "models/deep/pending.dat") == b"changed"


@pytest.mark.skipif(os.name != "posix", reason="POSIX symlinks")
def test_shared_walk_does_not_follow_links(repo):
    write(repo, "run/a.txt", "content")
    (repo.root / "alias").symlink_to("run", target_is_directory=True)
    with pytest.raises(RuntimeError, match="symbolic link"):
        repo.add(["run", "alias/a.txt"])
    assert staged(repo) == {}
    repo.add(["run", "alias"])
    assert staged(repo) == {"alias": "add", "run/a.txt": "add"}


def test_a_foreign_lock_rolls_back_every_directory(repo):
    write(repo, "a/part.txt", "old")
    write(repo, "b/part.txt", "old")
    repo.add(["."])
    repo.commit("base")
    write(repo, "a/part.txt", "changed")
    write(repo, "b/part.txt", "changed")
    write(repo, "a/new.txt", "new")
    repo.lock("b/part.txt", owner="Other")
    with pytest.raises(RuntimeError, match="locked by Other"):
        repo.add(["b", "a"])
    assert staged(repo) == {}
    assert not (repo.root / ".talos/transition").exists()
    repo.unlock("b/part.txt", force=True)
    repo.add(["b", "a"])
    assert staged(repo) == {"a/new.txt": "add", "a/part.txt": "modify", "b/part.txt": "modify"}


def test_a_binary_conflict_blocks_every_directory(repo):
    write(repo, "parts/wing.step", "base")
    repo.add(["."])
    repo.commit("base")
    repo.branch_create("other")
    write(repo, "parts/wing.step", "main design")
    repo.add(["parts"])
    repo.commit("main")
    repo.checkout("other")
    write(repo, "parts/wing.step", "other wing design")
    repo.add(["parts"])
    repo.commit("other")
    assert repo.merge("main")["status"] == "conflict"
    write(repo, "notes/a.txt", "new")
    before = repo.status()
    with pytest.raises(RuntimeError, match="choose --ours or --theirs"):
        repo.add(["notes", "parts"])
    after = repo.status()
    assert after["staged"] == before["staged"]
    assert after["conflicts"] == before["conflicts"] != []


def test_sparse_and_lazy_directories_keep_their_state(repo):
    write(repo, "assembly/wing.txt", "wing")
    write(repo, "studies/cfd.txt", "cfd")
    repo.add(["."])
    repo.commit("base")
    repo.set_sparse_patterns(["assembly", ".talosignore"])
    assert not (repo.root / "studies/cfd.txt").exists()
    repo.add(["studies", "assembly", "."])
    status = repo.status()
    assert status["sparse_excluded"] == ["studies/cfd.txt"]
    assert status["staged"] == status["deleted"] == []

    write(repo, "assembly/a/model.txt", "model")
    write(repo, "extra/model.txt", "another model")
    repo.add(["extra", "assembly/a"], lazy=True)
    assert {row["path"]: row["hydration"] for row in repo.status()["staged"]} == {
        "assembly/a/model.txt": "lazy",
        "extra/model.txt": "lazy",
    }
