from __future__ import annotations

import json
from pathlib import Path

from talos_ci._native import NativeRepo


class WorkspaceHistory:
    _native: NativeRepo

    def artifact_blame(self, path: str, revision: str = "HEAD") -> dict:
        return json.loads(self._native.artifact_blame_json(path, revision))

    def parameter_history(self, path: str, key: str, revision: str = "HEAD") -> list[dict]:
        return json.loads(self._native.parameter_history_json(path, key, revision))

    def historical_search(
        self, needle: str, revision: str = "HEAD", path: str | None = None
    ) -> list[dict]:
        return json.loads(self._native.historical_search_json(needle, revision, path))

    def sparse_patterns(self) -> list[str]:
        return self._native.sparse_patterns()

    def set_sparse_patterns(self, patterns: list[str]) -> None:
        self._native.set_sparse_patterns(patterns)

    def worktree_list(self) -> list[dict]:
        return json.loads(self._native.worktree_list_json())

    def worktree_add(
        self, path: Path, revision: str, *, detached: bool = False, lazy: bool = False
    ) -> dict:
        return json.loads(self._native.worktree_add_json(str(path), revision, detached, lazy))

    def worktree_remove(self, path: Path) -> None:
        self._native.worktree_remove(str(path))

    def bisect_lock(self):
        return self._native.bisect_lock()

    def bisect_start(self, good: str, bad: str, max_runs: int) -> dict:
        return json.loads(self._native.bisect_start_json(good, bad, max_runs))

    def bisect_status(self) -> dict:
        return json.loads(self._native.bisect_status_json())

    def bisect_next(self, runner: dict) -> dict:
        return json.loads(self._native.bisect_next_json(json.dumps(runner)))

    def bisect_result(self, revision: str, passed: bool) -> dict:
        return json.loads(self._native.bisect_result_json(revision, passed))

    def bisect_materialize(self, revision: str, directory: str) -> None:
        self._native.bisect_materialize(revision, directory)

    def bisect_reset(self) -> None:
        self._native.bisect_reset()
