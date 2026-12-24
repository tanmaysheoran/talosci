from __future__ import annotations

import errno
import os
import re
import shutil
import stat
from collections import defaultdict
from pathlib import Path, PurePosixPath

from .custody import StudyError, digest, file_sha256

METADATA = frozenset({".git", ".talos"})
ATTRIBUTES = ".gitattributes"
IGNORES = (".gitignore", ".talosignore")
REGULAR = "100644"
EXECUTABLE = "100755"
POINTER = re.compile(
    rb"\Aversion https://git-lfs\.github\.com/spec/v1\noid sha256:([0-9a-f]{64})\nsize (\d+)\n\Z"
)
SHA256 = re.compile(r"[0-9a-f]{64}")
BRANCH = re.compile(r"[a-z][a-z0-9-]{0,40}")
UNSAFE = re.compile(r"[\x00-\x1f\x7f\\\ud800-\udfff]")
RESERVED = re.compile(r"\.(git|talos)[ .]*(:.*)?|git~\d+", re.IGNORECASE)


class VerificationError(ValueError):
    pass


def check_path(path) -> str:
    if not isinstance(path, str) or UNSAFE.search(path) or path.startswith("-"):
        raise StudyError(f"unsafe path {path!r}")
    for part in path.split("/"):
        if part in {"", ".", ".."} or RESERVED.fullmatch(part) or len(part.encode()) > 255:
            raise StudyError(f"unsafe path {path!r}")
    return path


def check_tree(files) -> None:
    if not isinstance(files, dict) or not files:
        raise StudyError("a prepared tree has no files")
    for path, entry in files.items():
        check_path(path)
        sound = isinstance(entry, dict) and entry.keys() == {"bytes", "mode", "sha256"}
        sound = sound and type(entry["bytes"]) is int and entry["bytes"] >= 0
        sound = sound and entry["mode"] in (REGULAR, EXECUTABLE)
        if not sound or not SHA256.fullmatch(str(entry["sha256"])):
            raise StudyError(f"malformed entry for {path!r}")
    for path in files:
        if any(str(parent) in files for parent in PurePosixPath(path).parents):
            raise StudyError(f"{path!r} lies below another file")


def check_topology(topology, count: int) -> None:
    if topology is None:
        return
    if not topology or not topology.keys() <= {"merge", "unrelated"}:
        raise StudyError("unknown prepared topology")
    names = [branch["branch"] for branch in topology.values()]
    if len(set(names)) != len(names) or {"main", "edit"} & set(names):
        raise StudyError("a prepared branch name is reserved or repeated")
    for kind, branch in topology.items():
        base, target = branch["base"], branch["revision"] if kind == "merge" else count + 1
        ordered = type(base) is int and type(target) is int and 1 <= base < target
        if not BRANCH.fullmatch(branch["branch"]) or not ordered:
            raise StudyError(f"malformed {kind} branch")
        if kind == "merge" and target > count:
            raise StudyError("the merge lies outside the prepared history")
        check_tree(branch["files"])


def exclusions(trees: list[dict], dropped) -> dict:
    names = {path: PurePosixPath(path).name for files in trees for path in files}
    if nested := sorted(p for p, name in names.items() if name == ATTRIBUTES != p):
        raise StudyError(f"nested attributes would change the LFS filter: {nested[:3]}")
    known, collisions = {ATTRIBUTES, *IGNORES}, []
    for files in trees:
        folded = defaultdict(list)
        for path in files:
            folded[path.casefold()].append(path)
        groups = [sorted(group) for group in folded.values() if len(group) > 1]
        collisions += [group for group in groups if group not in collisions]
    return {
        "dropped": sorted(dropped),
        "ignore_files": sorted(p for p, name in names.items() if name in IGNORES),
        "case_variants": sorted(
            p for p, name in names.items() if name not in known and name.casefold() in known
        ),
        "case_collisions": sorted(collisions),
    }


def identity(path: Path) -> dict:
    info = path.lstat()
    if not stat.S_ISREG(info.st_mode):
        raise VerificationError(f"{path.name} is not a regular file")
    mode = EXECUTABLE if info.st_mode & stat.S_IXUSR else REGULAR
    return {"bytes": info.st_size, "sha256": file_sha256(path), "mode": mode}


def content_digest(files: dict[str, dict]) -> str:
    return digest({p: {"bytes": f["bytes"], "sha256": f["sha256"]} for p, f in files.items()})


def workspace_paths(root: Path) -> set[str]:
    found = set()
    for parent, dirs, names in os.walk(root):
        if Path(parent) == root:
            dirs[:] = [d for d in dirs if d not in METADATA]
            names = [n for n in names if n not in METADATA]
        links = [d for d in dirs if os.path.islink(os.path.join(parent, d))]
        found.update((Path(parent) / n).relative_to(root).as_posix() for n in (*names, *links))
    return found


def manifest(root: Path) -> dict[str, dict]:
    return {path: identity(root / path) for path in sorted(workspace_paths(root))}


def in_subset(path: str, subset: list[str]) -> bool:
    return any(path == item or (item.endswith("/") and path.startswith(item)) for item in subset)


def lfs_pointer(path: Path) -> tuple[str, int] | None:
    if path.is_symlink() or path.stat().st_size > 1024:
        return None
    match = POINTER.match(path.read_bytes())
    return (match.group(1).decode(), int(match.group(2))) if match else None


def verify(
    root: Path,
    expected: dict[str, dict],
    *,
    subset: list[str] | None = None,
    pointers: bool = False,
) -> dict:
    present = workspace_paths(root)
    if extra := sorted(present - expected.keys()):
        raise VerificationError(f"unexpected paths {extra[:5]}")
    required = {p for p in expected if subset is None or in_subset(p, subset)}
    if missing := sorted(required - present):
        raise VerificationError(f"missing paths {missing[:5]}")
    report = {"files": 0, "bytes": 0, "pointers": 0, "absent": len(expected) - len(present)}
    for path in sorted(present):
        wanted = expected[path]
        if path not in required and pointers:
            pointer = lfs_pointer(root / path)
            if pointer is not None:
                if pointer != (wanted["sha256"], wanted["bytes"]):
                    raise VerificationError(f"pointer for {path} names other content")
                mode = identity(root / path)["mode"]
                if mode != wanted["mode"]:
                    raise VerificationError(f"mode mismatch in pointer {path}: {mode}")
                report["pointers"] += 1
                continue
        found = identity(root / path)
        if (found["bytes"], found["sha256"]) != (wanted["bytes"], wanted["sha256"]):
            raise VerificationError(f"byte mismatch in {path}")
        if found["mode"] != wanted["mode"]:
            raise VerificationError(f"mode mismatch in {path}: {found['mode']}")
        report["files"] += 1
        report["bytes"] += wanted["bytes"]
    return report


def usage(roots, exclude: frozenset[str] = frozenset()) -> dict:
    seen: set[tuple[int, int]] = set()
    total = {"bytes": 0, "allocated_bytes": 0, "files": 0, "paths": 0, "dirs": 0}
    for root in map(Path, roots):
        if not root.exists():
            continue
        for parent, dirs, names in os.walk(root):
            if Path(parent) == root:
                dirs[:] = [d for d in dirs if d not in exclude]
                names = [n for n in names if n not in exclude]
            total["dirs"] += len(dirs)
            for name in names:
                info = os.lstat(os.path.join(parent, name))
                total["paths"] += 1
                key = (info.st_dev, info.st_ino)
                if key in seen:
                    continue
                seen.add(key)
                total["files"] += 1
                total["bytes"] += info.st_size
                total["allocated_bytes"] += info.st_blocks * 512
    return total


def clone_usage(root: Path, meta: str) -> dict:
    return {
        "store": usage([root / meta]),
        "worktree": usage([root], exclude=frozenset({meta})),
        "total": usage([root]),
    }


def blob_name(entry: dict) -> str:
    return f"{entry['sha256']}.{'x' if entry['mode'] == EXECUTABLE else 'r'}"


def place(source: Path, dest: Path) -> bool:
    dest.parent.mkdir(parents=True, exist_ok=True)
    try:
        os.link(source, dest)
        return True
    except OSError as exc:
        if exc.errno not in {errno.EXDEV, errno.EMLINK, errno.EPERM}:
            raise
    shutil.copyfile(source, dest)
    shutil.copymode(source, dest)
    return False


def move_tree(root: Path, before: dict, after: dict, blobs: Path) -> dict:
    removed = {path for path, entry in before.items() if after.get(path) != entry}
    for path in removed:
        (root / path).unlink()
    for path in sorted(removed, key=lambda item: -item.count("/")):
        parent = (root / path).parent
        while parent != root and parent.exists() and not any(parent.iterdir()):
            parent.rmdir()
            parent = parent.parent
    linked = copied = 0
    for path, entry in after.items():
        if before.get(path) == entry:
            continue
        if place(blobs / blob_name(entry), root / path):
            linked += 1
        else:
            copied += 1
    return {"removed": len(removed), "linked": linked, "copied": copied}
