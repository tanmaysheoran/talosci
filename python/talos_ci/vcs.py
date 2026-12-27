"""Python bindings for the Talos VCS, with optional lap simulation wrappers."""

from __future__ import annotations

import json
from importlib import import_module
from pathlib import Path
from types import ModuleType
from typing import Any, Literal

from talos_ci._native import (
    NativeRepo,
    canonicalize_stl_file,
    compute_derivation_key,
    generate_wing_stl,
    global_config_get,
    global_config_list_json,
    global_config_set,
    global_config_unset,
    global_effective_author,
    mesh_bench_json,
    replace_file_durably,
)
from talos_ci._optional import install_hint
from talos_ci.changes import WorkspaceChanges
from talos_ci.mesh_merge import MeshMergeMixin
from talos_ci.references import References
from talos_ci.replay import Replay
from talos_ci.workspace_history import WorkspaceHistory


def replace_durably(path: Path, data: bytes, boundary: Path) -> None:
    """Replace a file, then sync every directory from its parent through `boundary`."""
    replace_file_durably(str(path), data, str(boundary))


def global_config_list() -> dict[str, str]:
    return json.loads(global_config_list_json())


def canonicalize_stl(in_path: str | Path, out_path: str | Path) -> dict[str, Any]:
    return json.loads(canonicalize_stl_file(str(in_path), str(out_path)))


def run_mesh_bench(input_path: str | Path | None = None) -> dict[str, Any]:
    arg = str(input_path) if input_path is not None else None
    return json.loads(mesh_bench_json(arg))


def derivation_key(
    stage: str,
    inputs: dict[str, str],
    params: dict[str, Any],
    solver_digest: str,
) -> str:
    return compute_derivation_key(
        stage,
        json.dumps(inputs, sort_keys=True),
        json.dumps(params, sort_keys=True),
        solver_digest,
    )


def _lapsim() -> ModuleType:
    try:
        return import_module("talos_lapsim")
    except ModuleNotFoundError as exc:
        if exc.name != "talos_lapsim":
            raise
        raise RuntimeError(
            "Lap simulation needs the 'lapsim' component.\n" + install_hint("lapsim")
        ) from exc


def builtin_circuits() -> list[str]:
    return _lapsim().builtin_circuits()


def simulate_lap(
    circuit: str,
    vehicle: dict[str, Any],
    aero_map: dict[str, Any],
) -> dict[str, Any]:
    return _lapsim().simulate_lap(circuit, vehicle, aero_map)


def simulate_suite(
    circuits: list[str],
    vehicle: dict[str, Any],
    aero_map: dict[str, Any],
) -> list[dict[str, Any]]:
    return _lapsim().simulate_suite(circuits, vehicle, aero_map)


def simulate_custom_track(
    track_spec: dict[str, Any],
    vehicle: dict[str, Any],
    aero_map: dict[str, Any],
) -> dict[str, Any]:
    return _lapsim().simulate_custom_track(track_spec, vehicle, aero_map)


class TalosRepository(References, WorkspaceChanges, Replay, WorkspaceHistory, MeshMergeMixin):
    """High-level interface to a `.talos/` engineering version control repository."""

    def __init__(self, native: NativeRepo) -> None:
        self._native = native

    @classmethod
    def init(cls, root: str | Path = ".", offline: bool = False) -> TalosRepository:
        return cls(NativeRepo.init(str(root), offline))

    @classmethod
    def open(cls, path: str | Path = ".") -> TalosRepository:
        return cls(NativeRepo.open(str(path)))

    @property
    def root(self) -> Path:
        return Path(self._native.root())

    def status(self) -> dict[str, Any]:
        return json.loads(self._native.status_json())

    def add(
        self,
        paths: list[str],
        *,
        lazy: bool = False,
        force_raw_cdc: bool = False,
    ) -> list[dict[str, Any]]:
        return json.loads(self._native.add_json(paths, lazy, force_raw_cdc))

    def ingest_file(self, rel_path: str) -> dict[str, Any]:
        return json.loads(self._native.ingest_file_json(rel_path))

    def ingest_bytes(self, rel_path: str, data: bytes) -> dict[str, Any]:
        return json.loads(self._native.ingest_bytes_json(rel_path, data))

    def read_artifact(self, artifact_id: str) -> bytes:
        return bytes(self._native.read_artifact(artifact_id))

    def materialize_artifact(self, artifact_id: str, rel_path: str) -> None:
        self._native.materialize_artifact(artifact_id, rel_path)

    def get_artifact(self, artifact_id: str) -> dict[str, Any]:
        return json.loads(self._native.get_artifact_json(artifact_id))

    def commit(
        self,
        message: str,
        *,
        author: str | None = None,
        actor_type: str = "human",
        derivations: list[str] | None = None,
        gate_summary: dict[str, int] | None = None,
        tags: list[str] | None = None,
    ) -> str:
        gs_json = json.dumps(gate_summary) if gate_summary is not None else None
        return self._native.commit(
            message,
            author,
            actor_type,
            derivations or [],
            gs_json,
            tags or [],
        )

    def log(
        self,
        rev: str | None = None,
        limit: int = 20,
        *,
        author: str | None = None,
        since: str | None = None,
        grep: str | None = None,
        paths: list[str] | None = None,
    ) -> list[dict[str, Any]]:
        excluded = set()
        if rev and ".." in rev:
            base, rev = rev.split("..", 1)
            excluded = {entry["id"] for entry in self.log(base or "HEAD", limit=0)}
            rev = rev or "HEAD"
        filtered = bool(author or grep or paths or excluded)
        entries = json.loads(self._native.log_json(rev, 0 if filtered else limit, since or None))
        if not filtered:
            return entries
        clean_paths = (
            [p.strip().removeprefix("./").rstrip("/") for p in paths if p.strip()]
            if paths
            else []
        )
        from functools import lru_cache

        def matches(rel: str) -> bool:
            return any(q in {"", "."} or rel == q or rel.startswith(q + "/") for q in clean_paths)

        @lru_cache(maxsize=32)
        def selected(snapshot):
            return {
                e["path"]: e["artifact_id"]
                for e in self.snapshot_tree(snapshot)["entries"]
                if matches(e["path"])
            }

        result = []
        for entry in entries:
            if entry["id"] in excluded:
                continue
            if (author and author not in entry["author"]) or (
                grep and grep not in entry["message"]
            ):
                continue
            if clean_paths:
                cur = selected(entry["id"])
                prev = selected(entry["parents"][0]) if entry["parents"] else {}
                changed = sorted(p for p in cur.keys() | prev.keys() if cur.get(p) != prev.get(p))
                if not changed:
                    continue
                entry["matched_paths"] = changed
            result.append(entry)
            if limit and len(result) == limit:
                break
        return result

    def branches(self) -> list[dict[str, Any]]:
        return json.loads(self._native.branch_list_json())

    def branch_create(self, name: str, start_rev: str | None = None) -> str:
        return self._native.branch_create(name, start_rev)

    def branch_delete(self, name: str, *, force: bool = False) -> None:
        self._native.branch_delete(name, force)

    def checkout(
        self,
        target_ref: str,
        *,
        lazy: bool = False,
        force: bool = False,
    ) -> str:
        return self._native.checkout(target_ref, lazy, force)

    def hydrate(self, paths: list[str] | None = None) -> list[str]:
        from talos_ci.remote import fetch_hydration_chunks

        fetch_hydration_chunks(self, paths or [])
        return json.loads(self._native.hydrate_json(paths or []))

    def merge(
        self, branch_or_rev: str, *, author: str | None = None, strategy: str = "default"
    ) -> dict[str, Any]:
        return json.loads(self._native.merge_strategy_json(branch_or_rev, strategy, author))

    def resolve(self, path: str, side: str) -> None:
        self._native.resolve(path, side)

    def lock(
        self,
        path: str,
        *,
        owner: str | None = None,
        reason: str = "",
    ) -> dict[str, Any]:
        return json.loads(self._native.lock_json(path, owner, reason))

    def unlock(self, path: str, *, force: bool = False) -> None:
        self._native.unlock(path, force)

    def record_derivation(self, derivation: dict[str, Any]) -> str:
        return self._native.record_derivation_json(json.dumps(derivation))

    def lookup_derivation(self, key: str) -> dict[str, Any] | None:
        res = self._native.lookup_derivation_json(key)
        return json.loads(res) if res is not None else None

    def snapshot_derivations(self, rev: str) -> list[dict[str, Any]]:
        return json.loads(self._native.snapshot_derivations_json(rev))

    def snapshot_tree(self, rev: str) -> dict[str, Any]:
        return json.loads(self._native.snapshot_tree_json(rev))

    def get_snapshot(self, rev: str) -> dict[str, Any]:
        return json.loads(self._native.get_snapshot_json(rev))

    def read_snapshot_file(self, rev: str, rel_path: str) -> bytes:
        return bytes(self._native.read_snapshot_file(rev, rel_path))

    def mesh_preview_at_rev(
        self, rev: str, rel_path: str, *, max_triangles: int = 40_000
    ) -> dict[str, Any]:
        return json.loads(self._native.mesh_preview_at_rev_json(rev, rel_path, max_triangles))

    def list_all_derivations(self) -> list[dict[str, Any]]:
        return json.loads(self._native.list_all_derivations_json())

    def lineage(self, target: str) -> dict[str, Any]:
        return json.loads(self._native.lineage_json(target))

    def gc(
        self,
        *,
        dry_run: bool = False,
        extra_roots: list[str] | None = None,
        prune_now: bool = False,
        confirmed: bool = False,
    ) -> dict[str, Any]:
        return json.loads(self._native.gc_json(dry_run, extra_roots, prune_now, confirmed))

    def mesh_inspect(self, path_or_hash: str) -> dict[str, Any]:
        return json.loads(self._native.mesh_inspect_json(path_or_hash))

    def mesh_verify(self, path_or_hash: str) -> dict[str, Any]:
        return json.loads(self._native.mesh_verify_json(path_or_hash))

    def mesh_preview(self, path_or_hash: str, *, max_triangles: int = 50_000) -> dict[str, Any]:
        return json.loads(self._native.mesh_preview_json(path_or_hash, max_triangles))


    def audit_verify(self) -> dict[str, Any]:
        return json.loads(self._native.audit_verify_json())

    def audit_summary(
        self,
        *,
        actor_type: str | None = None,
        limit: int = 100,
    ) -> dict[str, Any]:
        return json.loads(self._native.audit_summary_json(actor_type, limit))


    def config_get(self, key: str, *, global_only: bool = False) -> str | None:
        return self._native.config_get(key, global_only)

    def set_gpu_preference(self, enabled: bool) -> None:
        """Override the saved compute setting for this repository handle only."""
        self._native.set_gpu_preference(enabled)

    def set_author_offset(self, minutes: int) -> None:
        """Record this UTC offset in snapshots created through this repository handle only."""
        self._native.set_author_offset(minutes)

    def local_gpu_preference(self) -> bool | None:
        """None means this repository inherits the machine's global setting."""
        return self._native.local_gpu_preference()

    def local_gpu_backend(self) -> Literal["cuda", "vulkan"] | None:
        """Return the saved backend override, or None when inherited."""
        return self._native.local_gpu_backend()

    def configure_mesh(self, *, gpu: bool | None, ugrid: bool, polymesh_delta: bool) -> None:
        """Save mesh storage and acceleration preferences in one config update."""
        self._native.configure_mesh(gpu, ugrid, polymesh_delta)

    def configure_mesh_backend(
        self,
        *,
        gpu: bool | None,
        ugrid: bool,
        polymesh_delta: bool,
        backend: Literal["cuda", "vulkan"] | None,
    ) -> None:
        """Save mesh settings and the backend atomically; None inherits the machine backend."""
        self._native.configure_mesh_backend(gpu, ugrid, polymesh_delta, backend)

    def config_set(self, key: str, value: str, *, global_: bool = False) -> None:
        self._native.config_set(key, value, global_)

    def config_unset(self, key: str, *, global_: bool = False) -> bool:
        return bool(self._native.config_unset(key, global_))

    def config_list(self, *, global_only: bool = False) -> dict[str, str]:
        return json.loads(self._native.config_list_json(global_only))

    def effective_author(self) -> str:
        return str(self._native.effective_author())

    def has_explicit_identity(self) -> bool:
        return bool(self._native.has_explicit_identity())

    def compare_and_swap_branch(
        self,
        branch: str,
        expected_old: str | None,
        new: str,
        *,
        actor: str | None = None,
        operation: str = "branch_update",
    ) -> bool:
        return self._native.compare_and_swap_branch(branch, expected_old, new, actor, operation)

    def record_run(self, actor_type: str, actor: str, snapshot: str | None, summary: dict) -> None:
        self._native.record_run(actor_type, actor, snapshot or "", json.dumps(summary))

    def backup_workspace_index(self, path: Path) -> None:
        self._native.backup_workspace_index(str(path))

    def audit_usage(self) -> dict[str, float]:
        return json.loads(self._native.audit_usage_json())

    def check_remote_allowed(self, url: str) -> None:
        self._native.check_remote_allowed(url)


__all__ = [
    "TalosRepository",
    "builtin_circuits",
    "canonicalize_stl",
    "derivation_key",
    "generate_wing_stl",
    "global_config_get",
    "global_config_list",
    "global_config_set",
    "global_config_unset",
    "global_effective_author",
    "run_mesh_bench",
    "simulate_custom_track",
    "simulate_lap",
    "simulate_suite",
]
