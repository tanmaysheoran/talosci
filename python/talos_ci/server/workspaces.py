"""Scratch workspaces with private staging and shared CAS and audit storage."""

import json
import os
import re
import shutil
import sqlite3
from collections.abc import Iterable
from contextlib import contextmanager
from hashlib import sha256
from pathlib import Path
from tempfile import TemporaryDirectory
from threading import RLock

from fastapi import HTTPException, Request

from talos_ci.pipeline.schema import PipelineConfig, load_pipeline_config
from talos_ci.protection import check_branch_update
from talos_ci.remote.transfer import layout_chunk_hashes
from talos_ci.vcs import TalosRepository

_locks: dict[Path, RLock] = {}
_locks_guard = RLock()
UTC_OFFSET_HEADER = "X-Talos-UTC-Offset"
MAX_OFFSET_MINUTES = 14 * 60
BRANCH = re.compile(r"[a-zA-Z0-9_-][a-zA-Z0-9_./-]{0,127}\Z")


def author_offset(request: Request) -> int:
    value = request.headers.get(UTC_OFFSET_HEADER, "0")
    if not re.fullmatch(r"-?[0-9]{1,3}", value) or abs(int(value)) > MAX_OFFSET_MINUTES:
        raise HTTPException(
            400, f"{UTC_OFFSET_HEADER} must be within {MAX_OFFSET_MINUTES} minutes of UTC."
        )
    return int(value)


def repo_lock(repo: TalosRepository) -> RLock:
    with _locks_guard:
        return _locks.setdefault(repo.root, RLock())


def branch_name(branch: str) -> str:
    branch = branch.removeprefix("refs/heads/")
    if (not BRANCH.fullmatch(branch) or branch == "HEAD"
            or any(part in {"", ".", ".."} or part.endswith(".lock") for part in branch.split("/"))):
        raise HTTPException(400, "Invalid branch name.")
    return branch


def branch_tip(repo: TalosRepository, branch: str) -> str | None:
    return next((item["target"] for item in repo.branches() if item["name"] == branch), None)


def protect_branch(branch: str, role: str, actor_type: str = "human") -> None:
    try:
        check_branch_update(branch, actor_type=actor_type, repo_admin=role == "admin")
    except ValueError as exc:
        raise HTTPException(403, str(exc)) from exc


def safe_path(root: Path, path: str) -> Path:
    if (not path or "\\" in path or "\0" in path
            or any(part in {"", ".", "..", ".talos"} for part in path.split("/"))):
        raise ValueError(f"Invalid repository path: {path!r}")
    resolved = (root / path).resolve()
    if not resolved.is_relative_to(root.resolve()) or resolved.is_relative_to(root / ".talos"):
        raise ValueError(f"Path escapes workspace: {path!r}")
    return resolved


def workspace_pipeline_config(root: Path) -> PipelineConfig:
    config = load_pipeline_config(root / "talos.yaml")
    for stage in config.stages.values():
        for path in stage.inputs.values():
            clean = path.split("#", 1)[0].rstrip("/")
            if clean and clean != ".":
                safe_path(root, clean)
        for path in stage.outputs.values():
            safe_path(root, path)
    return config


def clear_scratch_locks(scratch: TalosRepository) -> None:
    """Drop copied lock rows from a scratch workspace after locks were verified on the source repo."""
    idx = scratch.root / ".talos" / "index.sqlite"
    if not idx.is_file():
        return
    conn = sqlite3.connect(idx)
    try:
        with conn:
            conn.execute("DELETE FROM locks")
    finally:
        conn.close()


def _scratch_owner(root: Path) -> str:
    return f"scratch:{root.resolve()}"


def release_workspace(source: TalosRepository, root: Path) -> None:
    source.unpin_gc(_scratch_owner(root))


def initialize_workspace(
    source: TalosRepository, root: Path, parent: str | None, *, branch: str | None = None,
    working: bool = False, materialize: Iterable[str] | None = None,
) -> TalosRepository:
    owner = _scratch_owner(root)
    source.pin_gc(owner, "workspace", sha256(os.fsencode(owner)).hexdigest())
    original = source.root / ".talos"
    metadata = root / ".talos"
    metadata.mkdir()
    for name in ("store", "audit"):
        (metadata / name).symlink_to(original / name, target_is_directory=True)
    shutil.copyfile(original / "config.toml", metadata / "config.toml")
    source.backup_workspace_index(metadata / "index.sqlite")

    (metadata / "HEAD").write_text(f"ref: refs/heads/{branch}\n" if branch else f"{parent or ''}\n")
    workspace = TalosRepository.open(root)
    workspace.set_author_offset(0)
    if parent and branch:
        workspace.set_branch_ref(branch, parent)
    parent_entries = source.snapshot_tree(parent)["entries"] if parent else []
    mode_by_path = {entry["path"]: entry.get("mode", "0644") for entry in parent_entries}
    parent_paths = [entry["path"] for entry in parent_entries]
    if materialize is not None:
        wanted = set(materialize) | {".talosignore"}
        paths = [p for p in parent_paths if p in wanted]
    else:
        paths = list(parent_paths)
    if working:
        status = source.status()
        paths.extend(status["untracked"])
        paths.extend(entry["path"] for entry in status["staged"])
    for path in dict.fromkeys(paths):
        dest = safe_path(root, path)
        if working:
            original_path = safe_path(source.root, path)
            if original_path.is_symlink():
                dest.parent.mkdir(parents=True, exist_ok=True)
                os.symlink(os.readlink(original_path), dest)
                continue
            if not original_path.is_file():
                continue
            dest.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(original_path, dest)
            shutil.copymode(original_path, dest)
        else:
            dest.parent.mkdir(parents=True, exist_ok=True)
            raw = source.read_snapshot_file(parent, path)
            mode = mode_by_path.get(path, "0644")
            if mode == "120000":
                os.symlink(raw.decode("utf-8"), dest)
            else:
                dest.write_bytes(raw)
                if mode == "0755":
                    dest.chmod(0o755)
    return workspace


@contextmanager
def workspace(source: TalosRepository, parent: str | None, *, work_dir: Path | None = None, **options):
    if work_dir is not None:
        work_dir.mkdir(parents=True, exist_ok=True)
    path = None
    try:
        with TemporaryDirectory(prefix="talos-workspace-", dir=work_dir) as name:
            path = Path(name).resolve()
            yield initialize_workspace(source, path, parent, **options)
    finally:
        if path is not None and not path.exists():
            release_workspace(source, path)


def import_artifact_layout(source: TalosRepository, scratch: TalosRepository, artifact: str) -> None:
    """Make the source's own representation satisfy an artifact prepared in scratch."""
    record = scratch.get_artifact(artifact)
    content = record["content_hash"]
    chunks = _source_chunks(source, content, record["size_bytes"])
    if chunks is None or not all(source.has_raw_blob("chunk", chunk) for chunk in chunks):
        source.import_raw_blob("layout", content, scratch.export_raw_blob("layout", content))
        chunks = _source_chunks(source, content, record["size_bytes"])
    source._confirm_raw_blobs("object", [artifact])
    source._confirm_raw_blobs("layout", [content])
    source._confirm_raw_blobs(
        "chunk", [chunk for chunk in chunks if source.has_raw_blob("chunk", chunk)]
    )


def _source_chunks(source: TalosRepository, content: str, size: int) -> list[str] | None:
    if not source.has_raw_blob("layout", content):
        return None
    layout = json.loads(source.export_raw_blob("layout", content))
    if layout["size_bytes"] != size:
        raise RuntimeError(f"Layout size does not match the artifact for {content}.")
    return layout_chunk_hashes(layout)


def publish_derivation(source: TalosRepository, scratch: TalosRepository, key: str) -> None:
    entry = scratch.lookup_derivation(key)
    deriv = entry["derivation"]
    for artifact in (*deriv["inputs"].values(), *deriv["outputs"].values()):
        import_artifact_layout(source, scratch, artifact)
    source.index_imported_derivation(entry["id"])


def enforce_locks(source: TalosRepository, changes: set[str], actor: str) -> None:
    for lock in source.status()["locks"]:
        if lock["path"] in changes and lock["owner"] != actor:
            raise HTTPException(423, f'{lock["path"]} is locked by {lock["owner"]}.')


def publish_snapshot(
    source: TalosRepository, scratch: TalosRepository, branch: str,
    parent: str | None, snapshot: str, actor: str, *, new_branch: bool = False,
    expected_source: tuple[str, str] | None = None,
) -> None:
    with repo_lock(source):
        expected_tip = None if new_branch else parent
        if branch_tip(source, branch) != expected_tip:
            raise HTTPException(
                409,
                "Branch already exists." if new_branch else "Branch moved since the selected snapshot.",
            )
        if expected_source is not None:
            src_branch, src_expected = expected_source
            if branch_tip(source, src_branch) != src_expected:
                raise HTTPException(
                    409,
                    f"Source branch '{src_branch}' moved since the merge started.",
                )
        new_entries = scratch.snapshot_tree(snapshot)["entries"]
        old_entries = source.snapshot_tree(parent)["entries"] if parent else []
        new = {entry["path"]: (entry["artifact_id"], entry.get("mode", "0644")) for entry in new_entries}
        old = {entry["path"]: (entry["artifact_id"], entry.get("mode", "0644")) for entry in old_entries}
        changes = {path for path in old.keys() | new.keys() if old.get(path) != new.get(path)}
        enforce_locks(source, changes, actor)
        for path in changes & new.keys():
            import_artifact_layout(source, scratch, new[path][0])
        for item in scratch.snapshot_derivations(snapshot):
            deriv = item["derivation"]
            for artifact in (*deriv["inputs"].values(), *deriv["outputs"].values()):
                import_artifact_layout(source, scratch, artifact)
            source.index_imported_derivation(item["id"])
        source.index_imported_snapshot(snapshot)
        if not source.compare_and_swap_branch(
            branch, expected_tip, snapshot, actor=actor, operation="workbench_publish"
        ):
            raise HTTPException(
                409,
                "Branch already exists." if new_branch else "Branch moved since the selected snapshot.",
            )
