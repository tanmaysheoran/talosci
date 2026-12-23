"""Branch, release, recovery and remote operations on a native repository."""

from __future__ import annotations

import json
from collections.abc import Callable, Iterable
from pathlib import Path
from typing import Any, Self

from talos_ci._native import NativeRepo

CONFIRM_BATCH = 1024


class References:
    _native: NativeRepo

    def resolve_rev(self, rev: str) -> str:
        return self._native.resolve_rev(rev)

    def reflog(self, reference: str | None = None, *, all: bool = False) -> list[dict]:
        return json.loads(self._native.reflog_json(reference, all))

    def current_branch(self) -> str | None:
        """Return the checked-out branch without walking workspace files."""
        return self._native.current_branch()

    def branch_rename(self, old: str, new: str) -> str:
        return self._native.branch_rename(old, new)

    def branch_set_upstream(self, branch: str, remote: str, remote_branch: str) -> None:
        self._native.branch_set_upstream(branch, remote, remote_branch)

    def branch_unset_upstream(self, branch: str) -> bool:
        return self._native.branch_unset_upstream(branch)

    def branch_upstream(self, branch: str) -> dict | None:
        return json.loads(self._native.branch_upstream_json(branch))

    def branch_tracking(self, branch: str) -> dict | None:
        return json.loads(self._native.branch_tracking_json(branch))

    def remote_branches(self) -> list[dict]:
        return json.loads(self._native.remote_branches_json())

    def tag_list(self) -> list[dict]:
        return json.loads(self._native.tag_list_json())

    def tag_create(
        self,
        name: str,
        start_rev: str | None = None,
        message: str | None = None,
        *,
        actor: str | None = None,
    ) -> str:
        return self._native.tag_create(name, start_rev, message, actor)

    def tag_delete(self, name: str) -> None:
        self._native.tag_delete(name)

    def merge_abort(self) -> dict:
        return json.loads(self._native.finish_merge_json(True))

    def merge_continue(self) -> dict:
        return json.loads(self._native.finish_merge_json(False))

    def pin_gc(self, owner: str, kind: str, snapshot_id: str) -> None:
        self._native.pin_gc(owner, kind, snapshot_id)

    def unpin_gc(self, owner: str) -> None:
        self._native.unpin_gc(owner)

    def fetch_local_remote(
        self, remote_name: str, branch: str | None = None, lazy: bool = False
    ) -> dict:
        return json.loads(self._native.fetch_local_remote_json(remote_name, branch, lazy))

    def list_local_remote_refs(self, remote_name: str) -> dict[str, str]:
        return json.loads(self._native.list_local_remote_refs_json(remote_name))

    def remote_tracking_refs(self, remote_name: str) -> dict[str, str]:
        return json.loads(self._native.remote_tracking_refs_json(remote_name))

    def delete_remote_ref(self, remote_name: str, branch: str, expected: str) -> bool:
        return self._native.delete_remote_ref(remote_name, branch, expected)

    def record_remote_ref(
        self, remote_name: str, branch: str, expected: str | None, target: str
    ) -> bool:
        return self._native.record_remote_ref(remote_name, branch, expected, target)

    def compare_and_swap_branch_with_lease(
        self, branch: str, previous: str, target: str, actor: str
    ) -> bool:
        return self._native.compare_and_swap_branch_with_lease(branch, previous, target, actor)

    def integrate_fast_forward(
        self, branch: str, target: str, lazy: bool = False, force: bool = False
    ) -> str:
        return self._native.integrate_fast_forward(branch, target, lazy, force)

    def import_remote_tag(self, tag: dict) -> None:
        self._native.import_remote_tag(json.dumps(tag))

    def get_local_remote_tag(self, remote: str, name: str) -> dict | None:
        return json.loads(self._native.get_local_remote_tag_json(remote, name))

    def push_local_remote_tag(self, remote: str, name: str) -> dict:
        return json.loads(self._native.push_local_remote_tag_json(remote, name))

    def fetch_local_remote_tag(self, remote: str, name: str, lazy: bool = False) -> dict:
        return json.loads(self._native.fetch_local_remote_tag_json(remote, name, lazy))

    def remote_add(
        self,
        name: str,
        url: str,
        *,
        endpoint: str | None = None,
        region: str | None = None,
    ) -> dict[str, Any]:
        return json.loads(self._native.remote_add_json(name, url, endpoint, region))

    def remote_remove(self, name: str) -> bool:
        return bool(self._native.remote_remove(name))

    def remote_list(self) -> dict[str, dict[str, Any]]:
        return json.loads(self._native.remote_list_json())

    def push_local_remote(
        self,
        remote_name: str,
        *,
        branch: str | None = None,
        expected_lease: str | None = None,
        destination: str | None = None,
    ) -> dict[str, Any]:
        return json.loads(
            self._native.push_local_remote_json(remote_name, branch, expected_lease, destination)
        )

    def pull_local_remote(
        self,
        remote_name: str,
        *,
        branch: str | None = None,
        lazy: bool = False,
    ) -> dict[str, Any]:
        return json.loads(self._native.pull_local_remote_json(remote_name, branch, lazy))

    @classmethod
    def clone_local_remote(
        cls,
        source_url: str,
        dest: str | Path,
        *,
        branch: str = "main",
        lazy: bool = False,
    ) -> tuple[Self, dict[str, Any]]:
        rep = json.loads(NativeRepo.clone_local_remote_json(source_url, str(dest), branch, lazy))
        return cls.open(dest), rep

    def collect_sync_inventory(self, rev: str) -> dict[str, Any]:
        return json.loads(self._native.collect_sync_inventory_json(rev))

    def has_raw_blob(self, kind: str, hash_hex: str) -> bool:
        return bool(self._native.has_raw_blob(kind, hash_hex))

    def export_raw_blob(self, kind: str, hash_hex: str) -> bytes:
        return bytes(self._native.export_raw_blob(kind, hash_hex))

    @property
    def _stored_lengths(self) -> Callable[[str, list[str]], list[int | None]] | None:
        return getattr(self._native, "_stored_lengths", None)

    def import_raw_blob(self, kind: str, hash_hex: str, data: bytes) -> None:
        self._native.import_raw_blob(kind, hash_hex, data)

    def _confirm_raw_blobs(self, kind: str, hash_ids: Iterable[str]) -> None:
        pending = list(hash_ids)
        for start in range(0, len(pending), CONFIRM_BATCH):
            self._native._confirm_raw_blobs(kind, pending[start : start + CONFIRM_BATCH])

    def index_imported_snapshot(self, snap_hex: str) -> None:
        self._native.index_imported_snapshot(snap_hex)

    def index_imported_derivation(self, deriv_hex: str) -> None:
        self._native.index_imported_derivation(deriv_hex)

    def set_branch_ref(self, branch: str, snap_hex: str) -> None:
        self._native.set_branch_ref(branch, snap_hex)

    def set_remote_ref(self, remote: str, branch: str, snap_hex: str) -> None:
        self._native.set_remote_ref(remote, branch, snap_hex)

    def get_ref(self, ref_name: str) -> str | None:
        return self._native.get_ref(ref_name)

    def is_ancestor(self, ancestor_hex: str, descendant_hex: str) -> bool:
        return bool(self._native.is_ancestor(ancestor_hex, descendant_hex))

    def record_push(self, actor_id: str, branch: str, old_tip: str | None, new_tip: str) -> None:
        self._native.record_push(actor_id, branch, old_tip, new_tip)
