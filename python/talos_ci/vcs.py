"""Ergonomic Python wrapper over the Rust `talos_ci._native` VCS engine."""

from __future__ import annotations

import json
from pathlib import Path
from typing import Any

from talos_ci._native import (
    NativeRepo,
    canonicalize_stl_file,
    generate_wing_stl,
    mesh_bench_json,
)


def canonicalize_stl(in_path: str | Path, out_path: str | Path) -> dict[str, Any]:
    return json.loads(canonicalize_stl_file(str(in_path), str(out_path)))


def run_mesh_bench(input_path: str | Path | None = None) -> dict[str, Any]:
    arg = str(input_path) if input_path is not None else None
    return json.loads(mesh_bench_json(arg))


class TalosRepository:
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

    def commit(
        self,
        message: str,
        *,
        author: str | None = None,
        actor_type: str = "human",
        derivations: list[str] | None = None,
        tags: list[str] | None = None,
    ) -> str:
        return self._native.commit(
            message,
            author,
            actor_type,
            derivations or [],
            tags or [],
        )

    def log(self, rev: str | None = None, limit: int = 20) -> list[dict[str, Any]]:
        return json.loads(self._native.log_json(rev, limit))

    def branches(self) -> list[dict[str, Any]]:
        return json.loads(self._native.branch_list_json())

    def branch_create(self, name: str, start_rev: str | None = None) -> str:
        return self._native.branch_create(name, start_rev)

    def branch_delete(self, name: str) -> None:
        self._native.branch_delete(name)

    def checkout(
        self,
        target_ref: str,
        *,
        lazy: bool = False,
        force: bool = False,
    ) -> str:
        return self._native.checkout(target_ref, lazy, force)

    def hydrate(self, paths: list[str] | None = None) -> list[str]:
        return json.loads(self._native.hydrate_json(paths or []))

    def diff(
        self,
        base_rev: str,
        head_rev: str,
        *,
        include_heatmap: bool = False,
    ) -> dict[str, Any]:
        return json.loads(self._native.diff_json(base_rev, head_rev, include_heatmap))

    def merge(self, branch_or_rev: str, *, author: str | None = None) -> dict[str, Any]:
        return json.loads(self._native.merge_json(branch_or_rev, author))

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

    def lineage(self, target: str) -> dict[str, Any]:
        return json.loads(self._native.lineage_json(target))

    def gc(self, *, dry_run: bool = False) -> dict[str, Any]:
        return json.loads(self._native.gc_json(dry_run))

    def mesh_inspect(self, path_or_hash: str) -> dict[str, Any]:
        return json.loads(self._native.mesh_inspect_json(path_or_hash))

    def mesh_verify(self, path_or_hash: str) -> dict[str, Any]:
        return json.loads(self._native.mesh_verify_json(path_or_hash))

    def mesh_preview(self, path_or_hash: str, *, max_triangles: int = 50_000) -> dict[str, Any]:
        return json.loads(self._native.mesh_preview_json(path_or_hash, max_triangles))


__all__ = [
    "TalosRepository",
    "canonicalize_stl",
    "generate_wing_stl",
    "run_mesh_bench",
]
