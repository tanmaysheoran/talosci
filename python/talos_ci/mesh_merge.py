"""Grouped OpenFOAM polyMesh merge, review, preview, and resolution mixin."""

from __future__ import annotations

import json
from pathlib import Path
from typing import Any

from talos_ci._native import NativeRepo


class MeshMergeMixin:
    """High-level mesh merge review and resolution wrappers on TalosRepository."""

    _native: NativeRepo

    def merge_v2(
        self, branch_or_rev: str, *, author: str | None = None, strategy: str = "default"
    ) -> dict[str, Any]:
        """Run a strategy merge and return the versioned v2 envelope."""
        return json.loads(self._native.merge_v2_json(branch_or_rev, strategy, author))

    def finish_merge_v2(self, *, abort: bool = False) -> dict[str, Any]:
        """Continue or abort a paused merge and return the versioned v2 envelope."""
        return json.loads(self._native.finish_merge_v2_json(abort))

    def mesh_policy_digest(self) -> str:
        """Return the effective mesh policy digest captured when opening this repository."""
        return self._native.mesh_policy_digest()

    def pending_mesh_merge(self) -> dict[str, Any] | None:
        """Return the active pending mesh merge report for this workspace, if any."""
        return json.loads(self._native.pending_mesh_merge_json())

    def mesh_merge_regions(
        self, group_key: str, *, cursor: int | None = None, limit: int = 100
    ) -> dict[str, Any]:
        """Return a paginated slice of regions for one pending mesh group."""
        return json.loads(self._native.mesh_merge_regions_json(group_key, cursor, limit))

    def mesh_merge_region(self, group_key: str, region_id: str) -> dict[str, Any]:
        """Return one authoritative region record by stable region ID."""
        return json.loads(self._native.mesh_merge_region_json(group_key, region_id))

    def mesh_merge_preview(
        self, group_key: str, side: str = "result", *, max_triangles: int = 20_000
    ) -> dict[str, Any]:
        """Return a bounded triangulated preview payload for base, ours, theirs, or result."""
        return json.loads(self._native.mesh_merge_preview_json(group_key, side, max_triangles))

    def resolve_mesh_region(
        self,
        group_key: str,
        region_id: str,
        choice: str,
        *,
        expected_generation: int | None = None,
        actor: str | None = None,
        request_id: str | None = None,
    ) -> dict[str, Any]:
        """Resolve disputed edits in one region and recompute the group candidate."""
        return json.loads(
            self._native.resolve_mesh_region_json(
                group_key, region_id, choice, expected_generation, actor, request_id
            )
        )

    def resolve_mesh_whole_group(
        self,
        group_key: str,
        side: str,
        *,
        expected_generation: int | None = None,
        actor: str | None = None,
        request_id: str | None = None,
    ) -> dict[str, Any]:
        """Explicitly select an entire side (ours, theirs, or base) for a mesh group."""
        return json.loads(
            self._native.resolve_mesh_whole_group_json(
                group_key, side, expected_generation, actor, request_id
            )
        )

    def accept_mesh_candidate(
        self,
        candidate_id: str,
        *,
        expected_generation: int | None = None,
        actor: str | None = None,
        request_id: str | None = None,
    ) -> dict[str, Any]:
        """Approve an exact validated candidate ID without finishing the enclosing merge."""
        return json.loads(
            self._native.accept_mesh_candidate_json(
                candidate_id, expected_generation, actor, request_id
            )
        )

    def accept_auto_mesh_merge(
        self,
        candidate_id: str,
        *,
        expected_generation: int | None = None,
        actor: str | None = None,
        request_id: str | None = None,
    ) -> dict[str, Any]:
        """Approve a candidate ID and complete the merge if no blockers remain."""
        return json.loads(
            self._native.accept_auto_mesh_merge_json(
                candidate_id, expected_generation, actor, request_id
            )
        )

    def adopt_mesh_result(
        self,
        group_key: str,
        *,
        from_dir: str | Path | None = None,
        expected_generation: int | None = None,
        actor: str | None = None,
    ) -> dict[str, Any]:
        """Validate and adopt a replacement mesh directory from disk or in-place workspace."""
        dir_arg = str(from_dir) if from_dir is not None else None
        return json.loads(
            self._native.adopt_mesh_result_json(group_key, dir_arg, expected_generation, actor)
        )

    def export_mesh_inputs(self, group_key: str, dest_dir: str | Path) -> dict[str, Any]:
        """Export resolved generation inputs and manifest to an empty external directory."""
        return json.loads(self._native.export_mesh_inputs_json(group_key, str(dest_dir)))

    def revalidate_mesh_candidate(self, group_key: str) -> dict[str, Any]:
        """Revalidate a pending mesh group against current staged inputs and policy."""
        return json.loads(self._native.revalidate_mesh_candidate_json(group_key))
