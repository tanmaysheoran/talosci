from __future__ import annotations

import ctypes
import os
import sqlite3
import stat
import sys
from collections.abc import Iterator
from contextlib import ExitStack, closing, contextmanager
from hashlib import sha256
from pathlib import Path
from uuid import uuid4

from fastapi import HTTPException

from talos_ci.server.project_mounts import has_mounts, mount_identity

_SUPPORTED = sys.platform.startswith("linux") or sys.platform == "darwin"


def repository_present(root: Path) -> bool:
    try:
        if not root.is_absolute() or root.resolve(strict=True) != root or not root.is_dir():
            return False
        control = root / ".talos"
        head = control / "HEAD"
        index = control / "index.sqlite"
        locator = control / "WORKTREE"
        return (
            control.is_dir() and not control.is_symlink() and head.is_file() and not head.is_symlink()
            and ((index.is_file() and not index.is_symlink())
                 or (locator.is_file() and not locator.is_symlink()))
        )
    except (OSError, RuntimeError, ValueError):
        return False


def run_database(root: Path) -> Path:
    return root / ".talos" / "workbench" / "runs.sqlite"


def _identity(info: os.stat_result) -> tuple[int, int]:
    return info.st_dev, info.st_ino


def _token(root: Path, workspace: os.stat_result, metadata: os.stat_result) -> str:
    identity = (*_identity(workspace), workspace.st_ctime_ns, *_identity(metadata))
    return sha256(os.fsencode(root) + b"\0" + repr(identity).encode()).hexdigest()


def delete_token(root: Path) -> str | None:
    if not _SUPPORTED or not repository_present(root):
        return None
    try:
        return _token(root, root.lstat(), (root / ".talos").lstat())
    except OSError:
        return None


def _conflict(detail: str) -> HTTPException:
    return HTTPException(409, detail)


@contextmanager
def _directory(name: str | Path, parent: int | None = None) -> Iterator[int]:
    fd = os.open(name, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW, dir_fd=parent)
    try:
        yield fd
    finally:
        os.close(fd)


def _same_mount(fd: int, mount: int | tuple[int, int]) -> None:
    if mount_identity(fd) != mount:
        raise _conflict("The project contains a mount point or is itself mounted.")


def _check_file(fd: int, name: str, *, optional: bool = False) -> bool:
    try:
        info = os.stat(name, dir_fd=fd, follow_symlinks=False)
    except FileNotFoundError:
        if optional:
            return False
        raise
    if not stat.S_ISREG(info.st_mode) or info.st_nlink != 1:
        raise _conflict("The project has invalid or shared Talos metadata.")
    return True


@contextmanager
def _native_lock(fd: int, name: str) -> Iterator[None]:
    import fcntl

    _check_file(fd, name, optional=True)
    lock = os.open(
        name, os.O_RDWR | os.O_CREAT | os.O_NOFOLLOW | os.O_NONBLOCK, 0o600, dir_fd=fd,
    )
    try:
        if not stat.S_ISREG(os.fstat(lock).st_mode) or os.fstat(lock).st_nlink != 1:
            raise _conflict("The project has an invalid or shared Talos lock.")
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError as exc:
            raise HTTPException(423, "The project is busy. Try again when its operations finish.") from exc
        if _identity(os.fstat(lock)) != _identity(os.stat(name, dir_fd=fd, follow_symlinks=False)):
            raise _conflict("The project's lock changed during deletion.")
        yield
    finally:
        os.close(lock)


_PENDING_MARKERS = {
    "BISECT", "MERGE_HEAD", "MERGE_STATE", "REBASE_BRANCH", "SEQUENCER", "transition",
}
_INDEX_CHECKS = (
    ("locks", "", "Remove all path locks before deleting the project."),
    ("linked_worktrees", "", "Remove all linked worktrees before deleting the primary project."),
    ("operations", "", None),
    ("pending_audit_events", "", None),
    ("gc_pins", "", None),
    ("conflicts", "", None),
    ("mesh_operations", " WHERE active = 1", None),
)
_PENDING = "The project has a pending operation. Complete or abort it before deleting the project."


def _read_database(path: Path) -> sqlite3.Connection:
    database = sqlite3.connect(path.as_uri() + "?mode=ro", uri=True, timeout=0)
    try:
        database.execute("PRAGMA trusted_schema = OFF")
    except sqlite3.Error:
        database.close()
        raise
    return database


def _check_idle(root: Path, control: int) -> None:
    names = set(os.listdir(control))
    if "WORKTREE" in names:
        raise _conflict("A linked worktree cannot be permanently deleted here.")
    if names & _PENDING_MARKERS:
        raise _conflict(_PENDING)
    if "workbench-merges" in names:
        with _directory("workbench-merges", control) as merges:
            if os.listdir(merges):
                raise _conflict(_PENDING)
    control_path = root / ".talos"
    if _identity(control_path.lstat()) != _identity(os.fstat(control)):
        raise _conflict("The project folder changed during deletion.")
    if sys.platform.startswith("linux"):
        control_path = Path("/proc/self/fd") / str(control)
    with closing(_read_database(control_path / "index.sqlite")) as db:
        if db.execute("PRAGMA user_version").fetchone()[0] != 4:
            raise _conflict("The project has an unsupported Talos index. Open it with the current Talos version.")
        for table, where, message in _INDEX_CHECKS:
            if db.execute(f"SELECT 1 FROM {table}{where} LIMIT 1").fetchone():
                raise _conflict(message or _PENDING)
    if "workbench" in names:
        with _directory("workbench", control) as workbench:
            if _check_file(workbench, "runs.sqlite", optional=True):
                with closing(_read_database(control_path / "workbench" / "runs.sqlite")) as db:
                    if db.execute("SELECT 1 FROM runs WHERE state IN ('queued', 'running') LIMIT 1").fetchone():
                        raise HTTPException(423, "The project has queued or running jobs.")


def _walk(
    parent: int, mount: int | tuple[int, int], device: int, *,
    control: bool = False, top: bool = True, remove: bool = False,
) -> None:
    if not os.access(".", os.W_OK | os.X_OK, dir_fd=parent):
        raise PermissionError("Project directory is not writable")
    with os.scandir(parent) as entries:
        for entry in entries:
            name = entry.name
            info = entry.stat(follow_symlinks=False)
            is_control = top and name == ".talos"
            if is_control and remove:
                continue
            if name.casefold() in {".talos", ".git"} and not is_control:
                raise _conflict("The project contains another repository.")
            if control and stat.S_ISLNK(info.st_mode):
                raise _conflict("The project has linked Talos metadata or shared storage.")
            if info.st_dev != device:
                raise _conflict("The project contains a mount point.")
            if stat.S_ISDIR(info.st_mode):
                with _directory(name, parent) as child:
                    _same_mount(child, mount)
                    if _identity(os.fstat(child)) != _identity(info):
                        raise _conflict("The project changed during deletion.")
                    _walk(child, mount, device, control=control or is_control, top=False, remove=remove)
                    if remove:
                        current = os.stat(name, dir_fd=parent, follow_symlinks=False)
                        if _identity(current) != _identity(info):
                            raise _conflict("The project changed during deletion.")
                        os.rmdir(name, dir_fd=parent)
            elif remove:
                os.unlink(name, dir_fd=parent)


def _guard_path(root: Path, protected: tuple[Path, ...]) -> None:
    home = Path.home().resolve()
    if not root.is_absolute() or ".." in root.parts or len(root.parts) < 3 or home.is_relative_to(root):
        raise _conflict("This project is in a protected location.")
    if any(root.is_relative_to(path) or path.is_relative_to(root) for path in protected):
        raise _conflict("This project overlaps Workbench configuration or storage.")
    for ancestor in root.parents:
        for marker in (".talos", ".git"):
            try:
                (ancestor / marker).lstat()
            except FileNotFoundError:
                continue
            raise _conflict("The project is inside another repository.")


def _check_mounts(root: Path) -> None:
    if has_mounts(root):
        raise _conflict("The project contains a mount point or is itself mounted.")


def _rename_no_replace(source: int, name: str, dest: int, target: str) -> None:
    libc = ctypes.CDLL(None, use_errno=True)
    if sys.platform == "darwin":
        rename = libc.renameatx_np
        no_replace = 0x00000004
    else:
        rename = libc.renameat2
        no_replace = 1
    rename.argtypes = (ctypes.c_int, ctypes.c_char_p, ctypes.c_int, ctypes.c_char_p, ctypes.c_uint)
    if rename(source, os.fsencode(name), dest, os.fsencode(target), no_replace) != 0:
        code = ctypes.get_errno()
        raise OSError(code, os.strerror(code))


def _erase_validated_tree(
    root: Path, parent: int, workspace: int, control: int, mount: int | tuple[int, int],
) -> None:
    quarantine = ".talos-delete-" + uuid4().hex
    os.mkdir(quarantine, mode=0o700, dir_fd=parent)
    moved = False
    try:
        with _directory(quarantine, parent) as private:
            _rename_no_replace(parent, root.name, private, "project")
            moved = True
            try:
                original = os.fstat(workspace)
                relocated = os.stat("project", dir_fd=private, follow_symlinks=False)
                if _identity(relocated) != _identity(original):
                    raise _conflict("The project folder changed during deletion.")
                _walk(workspace, mount, original.st_dev, remove=True)
                metadata = os.stat(".talos", dir_fd=workspace, follow_symlinks=False)
                if _identity(metadata) != _identity(os.fstat(control)):
                    raise _conflict("The project metadata changed during deletion.")
                _walk(control, mount, original.st_dev, control=True, top=False, remove=True)
                os.rmdir(".talos", dir_fd=workspace)
                os.rmdir("project", dir_fd=private)
                moved = False
            except (OSError, HTTPException, RuntimeError):
                try:
                    _rename_no_replace(private, "project", parent, root.name)
                except OSError as exc:
                    raise _conflict(
                        f"Could not restore the project folder. Remaining files are in {root.parent / quarantine / 'project'}."
                    ) from exc
                moved = False
                raise
    finally:
        if not moved:
            os.rmdir(quarantine, dir_fd=parent)


def erase_project(root: Path, expected: str, protected: tuple[Path, ...]) -> None:
    if not _SUPPORTED:
        raise HTTPException(501, "Permanent project deletion is unavailable on this platform.")
    try:
        _guard_path(root, protected)
        with ExitStack() as stack:
            parent = stack.enter_context(_directory(root.anchor))
            for part in root.parts[1:-1]:
                fd = stack.enter_context(_directory(part, parent))
                parent = fd
            workspace = stack.enter_context(_directory(root.name, parent))
            control = stack.enter_context(_directory(".talos", workspace))
            root_info, control_info = os.fstat(workspace), os.fstat(control)
            if _token(root, root_info, control_info) != expected:
                raise _conflict("The project folder changed. Refresh the project list and confirm again.")
            _check_mounts(root)
            mount = mount_identity(parent)
            _same_mount(workspace, mount)
            _same_mount(control, mount)
            if "WORKTREE" in os.listdir(control):
                raise _conflict("A linked worktree cannot be permanently deleted here.")
            for name in ("HEAD", "config.toml", "index.sqlite"):
                _check_file(control, name)
            for name in ("index.sqlite-wal", "index.sqlite-shm"):
                _check_file(control, name, optional=True)
            stack.enter_context(_native_lock(control, "bisect.lock"))
            stack.enter_context(_native_lock(control, "write.lock"))
            _walk(workspace, mount, root_info.st_dev)
            _check_idle(root, control)

            for fd, entry, info in (
                (parent, root.name, root_info),
                (workspace, ".talos", control_info),
            ):
                if _identity(os.stat(entry, dir_fd=fd, follow_symlinks=False)) != _identity(info):
                    raise _conflict("The project folder changed during deletion.")
            if _identity(root.lstat()) != _identity(root_info):
                raise _conflict("The project folder changed during deletion.")
            _check_mounts(root)
            _erase_validated_tree(root, parent, workspace, control, mount)
    except PermissionError as exc:
        raise HTTPException(403, "The server does not have permission to delete the project.") from exc
    except (OSError, sqlite3.Error, AttributeError, RuntimeError, ValueError) as exc:
        raise _conflict("Could not safely delete the project. Its Workbench registration was kept.") from exc
