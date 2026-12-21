"""Persistent history operations with structured replay instructions."""

from __future__ import annotations

import json

from talos_ci._native import NativeRepo


class Replay:
    _native: NativeRepo

    def amend(self, message: str | None = None) -> str:
        return self._native.amend(message)

    def rewrite_info(self, rev: str = "HEAD") -> list[dict]:
        return json.loads(self._native.rewrite_info_json(rev))

    def resume(self, kind: str, action: str = "continue") -> dict:
        return json.loads(self._native.resume_sequence_json(kind, action))

    def _play(self, kind, steps, *, onto=None, no_commit=False, mainline=None, revision_range=None):
        return json.loads(
            self._native.start_sequence_json(
                kind, json.dumps(steps), onto, no_commit, mainline, revision_range
            )
        )

    def cherry_pick(
        self, rev: str, *, no_commit: bool = False, mainline: int | None = None
    ) -> dict:
        ids = (
            json.loads(self._native.replay_range_json(*rev.split("..", 1), False))
            if ".." in rev
            else [self._native.resolve_rev(rev)]
        )
        steps = [{"action": "pick", "revision": rev} for rev in ids]
        return self._play("cherry-pick", steps, no_commit=no_commit, mainline=mainline)

    def revert(self, rev: str, *, no_commit: bool = False, mainline: int | None = None) -> dict:
        steps = [{"action": "pick", "revision": self._native.resolve_rev(rev)}]
        return self._play("revert", steps, no_commit=no_commit, mainline=mainline)

    def rebase_plan(self, upstream: str, branch: str = "HEAD") -> list[dict]:
        ids = json.loads(self._native.replay_range_json(upstream, branch, True))
        return [{"action": "pick", "revision": rev} for rev in ids]

    def rebase(
        self,
        upstream: str,
        *,
        onto: str | None = None,
        branch: str | None = None,
        steps: list[dict] | None = None,
        preserve_merges: bool = False,
    ) -> dict:
        if preserve_merges:
            if steps is not None:
                raise ValueError("merge-preserving rebase does not accept interactive steps")
            return json.loads(self._native.graph_rebase_json(upstream, onto, branch))
        if steps is None:
            steps = self.rebase_plan(upstream, branch or "HEAD")
        return self._play("rebase", steps, onto=onto or upstream, revision_range=(upstream, branch))
