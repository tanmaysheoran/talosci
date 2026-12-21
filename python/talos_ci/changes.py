"""Workspace editing and inspection."""

from __future__ import annotations

import json

from talos_ci._native import NativeRepo


class WorkspaceChanges:
    _native: NativeRepo

    def unstage(self, paths: list[str] | None = None) -> None:
        self._native.unstage(paths or [])

    def restore(self, paths: list[str], *, source: str | None = None, staged: bool = False) -> None:
        self._native.restore(paths, source, staged)

    def reset(self, rev: str = "HEAD", mode: str = "mixed") -> str:
        return self._native.reset(rev, mode)

    def rm(self, path: str, *, cached: bool = False) -> None:
        self._native.remove_file(path, cached)

    def mv(self, path: str, destination: str) -> None:
        self._native.move_file(path, destination)

    def hunks(self, path: str, *, split: bool = False) -> list[dict]:
        return json.loads(self._native.hunks_json(path, split))

    def stage_hunks(self, path: str, ids: list[str], *, split: bool = False) -> None:
        self._native.stage_hunks(path, ids, split)

    def diff(
        self,
        base_rev: str | None = None,
        head_rev: str | None = None,
        *,
        staged: bool = False,
        paths: list[str] | None = None,
        include_heatmap: bool = False,
    ) -> dict:
        return json.loads(
            self._native.compare_json(base_rev, head_rev, staged, paths or [], include_heatmap)
        )

    def stash_push(self, message: str = "", *, untracked: bool = False) -> None:
        self._native.stash_push(message, untracked)

    def stash_list(self) -> list[dict]:
        return json.loads(self._native.stash_list_json())

    def stash_show(self, n: int = 0) -> dict:
        return json.loads(self._native.stash_show_json(n))

    def stash_apply(self, n: int = 0, *, index: bool = False, pop: bool = False) -> None:
        self._native.stash_apply(n, pop, index)

    def stash_pop(self, n: int = 0, *, index: bool = False) -> None:
        self.stash_apply(n, index=index, pop=True)

    def stash_drop(self, n: int = 0) -> None:
        self._native.stash_drop(n)

    def stash_clear(self) -> None:
        self._native.stash_drop(None)
