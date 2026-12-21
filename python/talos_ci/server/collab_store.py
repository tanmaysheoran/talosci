"""Per-repository SQLite collaboration store (`.talos/workbench/collab.sqlite`) for PRs, reviews, policies, and webhooks."""

from __future__ import annotations

import json
import sqlite3
from pathlib import Path
from typing import Any
from uuid import uuid4

from talos_ci.server.sqlite_store import SqliteStore
from talos_ci.server.sqlite_store import now_iso as _now_iso

DEFAULT_POLICY: dict[str, Any] = {
    "auto_ci_on_pr": True,
    "auto_ci_on_push": False,
    "auto_ci_profile": "fast",
    "require_passing_gates": False,
    "required_approvals": 0,
}


class CollabStore(SqliteStore):
    """WAL-mode SQLite store for Pull Requests, reviews, 3D-pinned comments, CI policy, and webhooks."""

    def __init__(self, repo_root: Path) -> None:
        self.repo_root = Path(repo_root).resolve()
        self.workbench_dir = self.repo_root / ".talos" / "workbench"
        self._init_store(self.workbench_dir / "collab.sqlite")
        self._init_schema()

    def _init_schema(self) -> None:
        with self._lock, self._connect() as db:
            db.executescript(
                """
                CREATE TABLE IF NOT EXISTS pull_requests (
                    number INTEGER PRIMARY KEY AUTOINCREMENT,
                    title TEXT NOT NULL,
                    description TEXT NOT NULL DEFAULT '',
                    source_branch TEXT NOT NULL,
                    target_branch TEXT NOT NULL,
                    author TEXT NOT NULL,
                    state TEXT NOT NULL DEFAULT 'open' CHECK(state IN ('open', 'closed', 'merged')),
                    head_snapshot TEXT,
                    base_snapshot TEXT,
                    latest_run_id TEXT,
                    created_at TEXT NOT NULL,
                    updated_at TEXT NOT NULL,
                    merged_at TEXT,
                    merged_by TEXT,
                    merge_snapshot_id TEXT
                );
                CREATE INDEX IF NOT EXISTS idx_pr_state ON pull_requests(state, updated_at DESC);
                CREATE INDEX IF NOT EXISTS idx_pr_source ON pull_requests(source_branch, state);

                CREATE TABLE IF NOT EXISTS pr_reviews (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    pr_number INTEGER NOT NULL REFERENCES pull_requests(number) ON DELETE CASCADE,
                    reviewer TEXT NOT NULL,
                    state TEXT NOT NULL CHECK(state IN ('approved', 'changes_requested', 'commented')),
                    body TEXT NOT NULL DEFAULT '',
                    snapshot_id TEXT,
                    created_at TEXT NOT NULL
                );
                CREATE INDEX IF NOT EXISTS idx_pr_reviews_pr ON pr_reviews(pr_number, id ASC);

                CREATE TABLE IF NOT EXISTS pr_comments (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    pr_number INTEGER NOT NULL REFERENCES pull_requests(number) ON DELETE CASCADE,
                    author TEXT NOT NULL,
                    body TEXT NOT NULL,
                    path TEXT,
                    anchor_json TEXT,
                    created_at TEXT NOT NULL
                );
                CREATE INDEX IF NOT EXISTS idx_pr_comments_pr ON pr_comments(pr_number, id ASC);

                CREATE TABLE IF NOT EXISTS repo_policy (
                    id INTEGER PRIMARY KEY CHECK(id = 1),
                    auto_ci_on_pr INTEGER NOT NULL DEFAULT 1,
                    auto_ci_on_push INTEGER NOT NULL DEFAULT 0,
                    auto_ci_profile TEXT NOT NULL DEFAULT 'fast',
                    require_passing_gates INTEGER NOT NULL DEFAULT 0,
                    required_approvals INTEGER NOT NULL DEFAULT 0
                );

                CREATE TABLE IF NOT EXISTS webhooks (
                    id TEXT PRIMARY KEY,
                    url TEXT NOT NULL,
                    provider TEXT NOT NULL DEFAULT 'generic' CHECK(provider IN ('generic', 'discord', 'slack')),
                    secret TEXT NOT NULL DEFAULT '',
                    events_json TEXT NOT NULL,
                    enabled INTEGER NOT NULL DEFAULT 1,
                    created_at TEXT NOT NULL
                );

                CREATE TABLE IF NOT EXISTS webhook_deliveries (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    webhook_id TEXT NOT NULL REFERENCES webhooks(id) ON DELETE CASCADE,
                    event TEXT NOT NULL,
                    status_code INTEGER,
                    ok INTEGER NOT NULL DEFAULT 0,
                    error TEXT,
                    created_at TEXT NOT NULL
                );
                CREATE INDEX IF NOT EXISTS idx_wh_deliv ON webhook_deliveries(webhook_id, id DESC);
                """
            )


    def get_policy(self) -> dict[str, Any]:
        with self._lock, self._connect() as db:
            row = db.execute("SELECT * FROM repo_policy WHERE id = 1").fetchone()
        if row is None:
            return dict(DEFAULT_POLICY)
        return {
            "auto_ci_on_pr": bool(row["auto_ci_on_pr"]),
            "auto_ci_on_push": bool(row["auto_ci_on_push"]),
            "auto_ci_profile": str(row["auto_ci_profile"] or "fast"),
            "require_passing_gates": bool(row["require_passing_gates"]),
            "required_approvals": int(row["required_approvals"] or 0),
        }

    def set_policy(self, **updates: Any) -> dict[str, Any]:
        cur = self.get_policy()
        cur.update({k: v for k, v in updates.items() if k in DEFAULT_POLICY and v is not None})
        with self._lock, self._connect() as db:
            db.execute(
                """
                INSERT INTO repo_policy(id, auto_ci_on_pr, auto_ci_on_push, auto_ci_profile, require_passing_gates, required_approvals)
                VALUES (1, ?, ?, ?, ?, ?)
                ON CONFLICT(id) DO UPDATE SET
                    auto_ci_on_pr = excluded.auto_ci_on_pr,
                    auto_ci_on_push = excluded.auto_ci_on_push,
                    auto_ci_profile = excluded.auto_ci_profile,
                    require_passing_gates = excluded.require_passing_gates,
                    required_approvals = excluded.required_approvals
                """,
                (
                    1 if cur["auto_ci_on_pr"] else 0,
                    1 if cur["auto_ci_on_push"] else 0,
                    str(cur["auto_ci_profile"]),
                    1 if cur["require_passing_gates"] else 0,
                    max(0, int(cur["required_approvals"])),
                ),
            )
        return self.get_policy()


    def _row_to_pr(self, row: sqlite3.Row) -> dict[str, Any]:
        out = dict(row)
        out["number"] = int(out["number"])
        return out

    def create_pr(
        self,
        *,
        title: str,
        description: str,
        source_branch: str,
        target_branch: str,
        author: str,
        head_snapshot: str | None,
        base_snapshot: str | None,
    ) -> dict[str, Any]:
        now = _now_iso()
        with self._lock, self._connect() as db:
            cur = db.execute(
                """
                INSERT INTO pull_requests(
                    title, description, source_branch, target_branch, author, state,
                    head_snapshot, base_snapshot, created_at, updated_at
                ) VALUES (?, ?, ?, ?, ?, 'open', ?, ?, ?, ?)
                """,
                (title, description, source_branch, target_branch, author, head_snapshot, base_snapshot, now, now),
            )
            num = int(cur.lastrowid)  # type: ignore[arg-type]
        return self.get_pr(num)  # type: ignore[return-value]

    def get_pr(self, number: int) -> dict[str, Any] | None:
        with self._lock, self._connect() as db:
            row = db.execute("SELECT * FROM pull_requests WHERE number = ?", (number,)).fetchone()
        return self._row_to_pr(row) if row is not None else None

    def list_prs(self, *, state: str | None = "open", limit: int = 100) -> list[dict[str, Any]]:
        with self._lock, self._connect() as db:
            if state and state != "all":
                rows = db.execute(
                    "SELECT * FROM pull_requests WHERE state = ? ORDER BY updated_at DESC, number DESC LIMIT ?",
                    (state, limit),
                ).fetchall()
            else:
                rows = db.execute(
                    "SELECT * FROM pull_requests ORDER BY updated_at DESC, number DESC LIMIT ?",
                    (limit,),
                ).fetchall()
        return [self._row_to_pr(r) for r in rows]

    def open_prs_for_branch(self, source_branch: str) -> list[dict[str, Any]]:
        with self._lock, self._connect() as db:
            rows = db.execute(
                "SELECT * FROM pull_requests WHERE source_branch = ? AND state = 'open' ORDER BY number ASC",
                (source_branch,),
            ).fetchall()
        return [self._row_to_pr(r) for r in rows]

    def open_pr_snapshots(self) -> list[str]:
        """Return snapshot IDs referenced by open PRs (used by GC to protect active reviews)."""
        with self._lock, self._connect() as db:
            rows = db.execute(
                "SELECT head_snapshot, base_snapshot FROM pull_requests WHERE state = 'open'"
            ).fetchall()
        snaps: list[str] = []
        for r in rows:
            if r["head_snapshot"]:
                snaps.append(str(r["head_snapshot"]))
            if r["base_snapshot"]:
                snaps.append(str(r["base_snapshot"]))
        return snaps

    def update_pr(self, number: int, **fields: Any) -> dict[str, Any] | None:
        allowed = {
            "title",
            "description",
            "state",
            "head_snapshot",
            "base_snapshot",
            "latest_run_id",
            "merged_at",
            "merged_by",
            "merge_snapshot_id",
        }
        cols: list[str] = []
        vals: list[Any] = []
        for k, v in fields.items():
            if k in allowed:
                cols.append(f"{k} = ?")
                vals.append(v)
        if not cols:
            return self.get_pr(number)
        cols.append("updated_at = ?")
        vals.append(_now_iso())
        vals.append(number)
        with self._lock, self._connect() as db:
            db.execute(f"UPDATE pull_requests SET {', '.join(cols)} WHERE number = ?", vals)
        return self.get_pr(number)


    def add_review(
        self,
        pr_number: int,
        *,
        reviewer: str,
        state: str,
        body: str = "",
        snapshot_id: str | None = None,
    ) -> dict[str, Any]:
        now = _now_iso()
        with self._lock, self._connect() as db:
            cur = db.execute(
                """
                INSERT INTO pr_reviews(pr_number, reviewer, state, body, snapshot_id, created_at)
                VALUES (?, ?, ?, ?, ?, ?)
                """,
                (pr_number, reviewer, state, body, snapshot_id, now),
            )
            db.execute("UPDATE pull_requests SET updated_at = ? WHERE number = ?", (now, pr_number))
            rid = int(cur.lastrowid)  # type: ignore[arg-type]
            row = db.execute("SELECT * FROM pr_reviews WHERE id = ?", (rid,)).fetchone()
        return dict(row)  # type: ignore[arg-type]

    def list_reviews(self, pr_number: int) -> list[dict[str, Any]]:
        with self._lock, self._connect() as db:
            rows = db.execute(
                "SELECT * FROM pr_reviews WHERE pr_number = ? ORDER BY id ASC",
                (pr_number,),
            ).fetchall()
        return [dict(r) for r in rows]

    def has_open_review(self, branch: str) -> bool:
        with self._lock, self._connect() as db:
            return bool(db.execute(
                "SELECT 1 FROM pull_requests WHERE state='open' AND (source_branch=? OR target_branch=?) LIMIT 1",
                (branch,branch),
            ).fetchone())

    def review_summary(self, pr_number: int, snapshot_id: str | None = None) -> dict[str, Any]:
        """Compute latest non-comment decision per reviewer."""
        reviews = self.list_reviews(pr_number)
        if snapshot_id:
            reviews = [r for r in reviews if r["snapshot_id"] == snapshot_id]
        latest_by_user: dict[str, str] = {}
        for r in reviews:
            if r["state"] in {"approved", "changes_requested"}:
                latest_by_user[r["reviewer"]] = r["state"]
        approvals = [u for u, st in latest_by_user.items() if st == "approved"]
        changes_requested = [u for u, st in latest_by_user.items() if st == "changes_requested"]
        return {
            "approvals": approvals,
            "approval_count": len(approvals),
            "changes_requested": changes_requested,
            "review_count": len(reviews),
        }

    def add_comment(
        self,
        pr_number: int,
        *,
        author: str,
        body: str,
        path: str | None = None,
        anchor: dict[str, Any] | None = None,
    ) -> dict[str, Any]:
        now = _now_iso()
        with self._lock, self._connect() as db:
            cur = db.execute(
                """
                INSERT INTO pr_comments(pr_number, author, body, path, anchor_json, created_at)
                VALUES (?, ?, ?, ?, ?, ?)
                """,
                (
                    pr_number,
                    author,
                    body,
                    path,
                    json.dumps(anchor) if anchor is not None else None,
                    now,
                ),
            )
            db.execute("UPDATE pull_requests SET updated_at = ? WHERE number = ?", (now, pr_number))
            cid = int(cur.lastrowid)  # type: ignore[arg-type]
            row = db.execute("SELECT * FROM pr_comments WHERE id = ?", (cid,)).fetchone()
        return self._row_to_comment(row)  # type: ignore[arg-type]

    def _row_to_comment(self, row: sqlite3.Row) -> dict[str, Any]:
        return {
            "id": int(row["id"]),
            "pr_number": int(row["pr_number"]),
            "author": row["author"],
            "body": row["body"],
            "path": row["path"],
            "anchor": json.loads(row["anchor_json"]) if row["anchor_json"] else None,
            "created_at": row["created_at"],
        }

    def list_comments(self, pr_number: int) -> list[dict[str, Any]]:
        with self._lock, self._connect() as db:
            rows = db.execute(
                "SELECT * FROM pr_comments WHERE pr_number = ? ORDER BY id ASC",
                (pr_number,),
            ).fetchall()
        return [self._row_to_comment(r) for r in rows]


    def _row_to_webhook(self, row: sqlite3.Row, *, include_secret: bool = False) -> dict[str, Any]:
        out: dict[str, Any] = {
            "id": row["id"],
            "url": row["url"],
            "provider": row["provider"],
            "events": json.loads(row["events_json"]) if row["events_json"] else [],
            "enabled": bool(row["enabled"]),
            "has_secret": bool(row["secret"]),
            "created_at": row["created_at"],
        }
        if include_secret:
            out["secret"] = row["secret"]
        return out

    def create_webhook(
        self,
        *,
        url: str,
        provider: str = "generic",
        secret: str = "",
        events: list[str] | None = None,
        enabled: bool = True,
    ) -> dict[str, Any]:
        wid = uuid4().hex[:16]
        now = _now_iso()
        ev_list = events or ["run.completed", "run.failed", "pr.opened", "pr.reviewed", "pr.merged"]
        with self._lock, self._connect() as db:
            db.execute(
                """
                INSERT INTO webhooks(id, url, provider, secret, events_json, enabled, created_at)
                VALUES (?, ?, ?, ?, ?, ?, ?)
                """,
                (wid, url, provider, secret, json.dumps(ev_list), 1 if enabled else 0, now),
            )
            row = db.execute("SELECT * FROM webhooks WHERE id = ?", (wid,)).fetchone()
        return self._row_to_webhook(row)  # type: ignore[arg-type]

    def list_webhooks(self, *, include_secret: bool = False) -> list[dict[str, Any]]:
        with self._lock, self._connect() as db:
            rows = db.execute("SELECT * FROM webhooks ORDER BY created_at DESC").fetchall()
        return [self._row_to_webhook(r, include_secret=include_secret) for r in rows]

    def get_webhook(self, webhook_id: str, *, include_secret: bool = False) -> dict[str, Any] | None:
        with self._lock, self._connect() as db:
            row = db.execute("SELECT * FROM webhooks WHERE id = ?", (webhook_id,)).fetchone()
        return self._row_to_webhook(row, include_secret=include_secret) if row is not None else None

    def delete_webhook(self, webhook_id: str) -> bool:
        with self._lock, self._connect() as db:
            cur = db.execute("DELETE FROM webhooks WHERE id = ?", (webhook_id,))
            return cur.rowcount > 0

    def _row_to_delivery(self, row: sqlite3.Row) -> dict[str, Any]:
        out = dict(row)
        out["id"] = int(out["id"])
        out["ok"] = bool(out["ok"])
        return out

    def record_delivery(
        self,
        webhook_id: str,
        *,
        event: str,
        status_code: int | None,
        ok: bool,
        error: str | None = None,
    ) -> dict[str, Any]:
        now = _now_iso()
        with self._lock, self._connect() as db:
            cur = db.execute(
                """
                INSERT INTO webhook_deliveries(webhook_id, event, status_code, ok, error, created_at)
                VALUES (?, ?, ?, ?, ?, ?)
                """,
                (webhook_id, event, status_code, 1 if ok else 0, error, now),
            )
            db.execute(
                """
                DELETE FROM webhook_deliveries
                WHERE webhook_id = ? AND id NOT IN (
                    SELECT id FROM webhook_deliveries WHERE webhook_id = ? ORDER BY id DESC LIMIT 50
                )
                """,
                (webhook_id, webhook_id),
            )
            did = int(cur.lastrowid)  # type: ignore[arg-type]
            row = db.execute("SELECT * FROM webhook_deliveries WHERE id = ?", (did,)).fetchone()
        return self._row_to_delivery(row)  # type: ignore[arg-type]

    def list_deliveries(self, webhook_id: str, limit: int = 20) -> list[dict[str, Any]]:
        with self._lock, self._connect() as db:
            rows = db.execute(
                "SELECT * FROM webhook_deliveries WHERE webhook_id = ? ORDER BY id DESC LIMIT ?",
                (webhook_id, limit),
            ).fetchall()
        return [self._row_to_delivery(r) for r in rows]
