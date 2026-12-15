"""SQLite-backed persistent run history, event log, and capped run log files per repository."""

from __future__ import annotations

import json
import sqlite3
from contextlib import contextmanager
from datetime import UTC, datetime
from pathlib import Path
from threading import RLock
from typing import Any

TERMINAL_STATES = frozenset({"completed", "failed", "cancelled", "interrupted"})
ACTIVE_STATES = frozenset({"queued", "running"})

MAX_LOG_BYTES = 1024 * 1024  # 1 MiB
LOG_HEAD_BYTES = 256 * 1024
LOG_TAIL_BYTES = 512 * 1024


def _now_iso() -> str:
    return datetime.now(UTC).isoformat()


def _duration_seconds(started_at: str | None, finished_at: str | None) -> float | None:
    if not started_at:
        return None
    try:
        start = datetime.fromisoformat(started_at)
        end = datetime.fromisoformat(finished_at) if finished_at else datetime.now(UTC)
        return max(0.0, round((end - start).total_seconds(), 3))
    except ValueError:
        return None


class RunStore:
    """Per-repository SQLite store at `.talos/workbench/runs.sqlite`."""

    def __init__(self, repo_root: Path) -> None:
        self.repo_root = Path(repo_root).resolve()
        self.workbench_dir = self.repo_root / ".talos" / "workbench"
        self.runs_dir = self.workbench_dir / "runs"
        self.db_path = self.workbench_dir / "runs.sqlite"
        self._lock = RLock()
        self.workbench_dir.mkdir(parents=True, exist_ok=True)
        self.runs_dir.mkdir(parents=True, exist_ok=True)
        self._init_schema()

    @contextmanager
    def _connect(self):
        conn = sqlite3.connect(self.db_path, timeout=5.0)
        conn.row_factory = sqlite3.Row
        conn.execute("PRAGMA journal_mode = WAL")
        conn.execute("PRAGMA busy_timeout = 5000")
        conn.execute("PRAGMA foreign_keys = ON")
        try:
            with conn:
                yield conn
        finally:
            conn.close()

    def _init_schema(self) -> None:
        with self._lock, self._connect() as db:
            db.executescript(
                """
                CREATE TABLE IF NOT EXISTS runs (
                    id TEXT PRIMARY KEY,
                    kind TEXT NOT NULL DEFAULT 'pipeline',
                    title TEXT NOT NULL DEFAULT '',
                    profile TEXT NOT NULL,
                    state TEXT NOT NULL,
                    actor TEXT NOT NULL,
                    actor_type TEXT NOT NULL DEFAULT 'human',
                    rev TEXT,
                    branch TEXT,
                    request_json TEXT,
                    config_json TEXT,
                    report_json TEXT,
                    error TEXT,
                    created_at TEXT NOT NULL,
                    started_at TEXT,
                    finished_at TEXT,
                    atr_units REAL,
                    passed INTEGER
                );
                CREATE INDEX IF NOT EXISTS idx_runs_created ON runs(created_at DESC);
                CREATE INDEX IF NOT EXISTS idx_runs_state ON runs(state);
                CREATE TABLE IF NOT EXISTS run_events (
                    run_id TEXT NOT NULL REFERENCES runs(id) ON DELETE CASCADE,
                    seq INTEGER NOT NULL,
                    timestamp TEXT NOT NULL,
                    level TEXT NOT NULL,
                    type TEXT NOT NULL,
                    message TEXT NOT NULL,
                    meta_json TEXT NOT NULL,
                    PRIMARY KEY(run_id, seq)
                );
                """
            )

    def create_run(
        self,
        *,
        run_id: str,
        kind: str = "pipeline",
        title: str = "",
        profile: str = "fast",
        actor: str = "local",
        actor_type: str = "human",
        rev: str | None = None,
        branch: str | None = None,
        request_data: dict[str, Any] | None = None,
        config_data: dict[str, Any] | None = None,
    ) -> dict[str, Any]:
        now = _now_iso()
        with self._lock, self._connect() as db:
            db.execute(
                """
                INSERT INTO runs(
                    id, kind, title, profile, state, actor, actor_type, rev, branch,
                    request_json, config_json, report_json, error,
                    created_at, started_at, finished_at, atr_units, passed
                ) VALUES (?, ?, ?, ?, 'queued', ?, ?, ?, ?, ?, ?, NULL, NULL, ?, NULL, NULL, NULL, NULL)
                """,
                (
                    run_id,
                    kind,
                    title or f"{profile} pipeline",
                    profile,
                    actor,
                    actor_type,
                    rev,
                    branch,
                    json.dumps(request_data) if request_data is not None else None,
                    json.dumps(config_data) if config_data is not None else None,
                    now,
                ),
            )
        return self.get_run(run_id)  # type: ignore[return-value]

    def update_run(self, run_id: str, **fields: Any) -> None:
        if not fields:
            return
        mapping = {
            "state": "state",
            "title": "title",
            "rev": "rev",
            "branch": "branch",
            "config": "config_json",
            "report": "report_json",
            "error": "error",
            "started_at": "started_at",
            "finished_at": "finished_at",
            "atr_units": "atr_units",
            "passed": "passed",
        }
        cols: list[str] = []
        vals: list[Any] = []
        for key, value in fields.items():
            col = mapping.get(key)
            if col is None:
                continue
            if col in {"config_json", "report_json"} and value is not None:
                value = json.dumps(value)
            if col == "passed" and value is not None:
                value = 1 if value else 0
            cols.append(f"{col} = ?")
            vals.append(value)
        if not cols:
            return
        vals.append(run_id)
        with self._lock, self._connect() as db:
            db.execute(f"UPDATE runs SET {', '.join(cols)} WHERE id = ?", vals)

    def append_event(self, run_id: str, event: dict[str, Any]) -> dict[str, Any]:
        with self._lock, self._connect() as db:
            row = db.execute(
                "SELECT COALESCE(MAX(seq), -1) AS max_seq FROM run_events WHERE run_id = ?",
                (run_id,),
            ).fetchone()
            seq = int(row["max_seq"]) + 1 if row else 0
            enriched = {
                "seq": seq,
                "type": str(event.get("type") or "log"),
                "level": str(event.get("level") or "info"),
                "message": str(event.get("message") or ""),
                "timestamp": str(event.get("timestamp") or _now_iso()),
                "meta": event.get("meta") if isinstance(event.get("meta"), dict) else {},
            }
            db.execute(
                """
                INSERT INTO run_events(run_id, seq, timestamp, level, type, message, meta_json)
                VALUES (?, ?, ?, ?, ?, ?, ?)
                """,
                (
                    run_id,
                    seq,
                    enriched["timestamp"],
                    enriched["level"],
                    enriched["type"],
                    enriched["message"],
                    json.dumps(enriched["meta"]),
                ),
            )
            return enriched

    def get_events(self, run_id: str, after: int = -1) -> list[dict[str, Any]]:
        with self._lock, self._connect() as db:
            rows = db.execute(
                """
                SELECT seq, timestamp, level, type, message, meta_json
                FROM run_events
                WHERE run_id = ? AND seq > ?
                ORDER BY seq ASC
                """,
                (run_id, after),
            ).fetchall()
        return [
            {
                "seq": int(r["seq"]),
                "timestamp": r["timestamp"],
                "level": r["level"],
                "type": r["type"],
                "message": r["message"],
                "meta": json.loads(r["meta_json"]) if r["meta_json"] else {},
            }
            for r in rows
        ]

    def log_path(self, run_id: str) -> Path:
        return self.runs_dir / f"{run_id}.log"

    def append_log(self, run_id: str, text: str) -> None:
        if not text:
            return
        path = self.log_path(run_id)
        with self._lock:
            path.parent.mkdir(parents=True, exist_ok=True)
            with path.open("a", encoding="utf-8", errors="replace") as fh:
                fh.write(text if text.endswith("\n") else text + "\n")
            self._maybe_truncate_log(path)

    def _maybe_truncate_log(self, path: Path) -> None:
        try:
            size = path.stat().st_size
            if size <= MAX_LOG_BYTES:
                return
            data = path.read_bytes()
            head = data[:LOG_HEAD_BYTES]
            tail = data[-LOG_TAIL_BYTES:]
            marker = (
                f"\n... [log truncated: kept first {LOG_HEAD_BYTES // 1024} KB "
                f"and last {LOG_TAIL_BYTES // 1024} KB of {size // 1024} KB] ...\n"
            ).encode()
            path.write_bytes(head + marker + tail)
        except OSError:
            pass

    def read_log(self, run_id: str) -> str:
        path = self.log_path(run_id)
        if not path.is_file():
            return ""
        return path.read_text(encoding="utf-8", errors="replace")

    def recover_interrupted(self) -> int:
        now = _now_iso()
        with self._lock, self._connect() as db:
            rows = db.execute(
                "SELECT id FROM runs WHERE state IN ('queued', 'running')"
            ).fetchall()
            if not rows:
                return 0
            for row in rows:
                run_id = row["id"]
                db.execute(
                    """
                    UPDATE runs
                    SET state = 'interrupted',
                        error = COALESCE(error, 'Server restarted while run was in progress.'),
                        finished_at = COALESCE(finished_at, ?)
                    WHERE id = ?
                    """,
                    (now, run_id),
                )
            return len(rows)

    def _row_to_dict(
        self,
        row: sqlite3.Row,
        *,
        include_details: bool = False,
        events: list[dict[str, Any]] | None = None,
    ) -> dict[str, Any]:
        report = json.loads(row["report_json"]) if row["report_json"] else None
        payload: dict[str, Any] = {
            "id": row["id"],
            "kind": row["kind"],
            "title": row["title"],
            "profile": row["profile"],
            "state": row["state"],
            "actor": row["actor"],
            "actor_type": row["actor_type"],
            "rev": row["rev"],
            "branch": row["branch"],
            "created_at": row["created_at"],
            "started_at": row["started_at"],
            "finished_at": row["finished_at"],
            "duration_seconds": _duration_seconds(row["started_at"], row["finished_at"]),
            "atr_units": row["atr_units"],
            "passed": None if row["passed"] is None else bool(row["passed"]),
            "report": report,
            "error": row["error"],
        }
        if include_details:
            payload["request"] = json.loads(row["request_json"]) if row["request_json"] else None
            payload["config"] = json.loads(row["config_json"]) if row["config_json"] else None
            stages: dict[str, dict[str, Any]] = {}
            for ev in events or []:
                meta = ev.get("meta") or {}
                stage = meta.get("stage")
                if not isinstance(stage, str):
                    continue
                if ev["type"] == "stage_started":
                    stages[stage] = {"status": "running", "stage": stage}
                elif ev["type"] in {"computed", "cache_hit"}:
                    stages[stage] = {**meta, "status": ev["type"]}
            payload["stages"] = stages
        return payload

    def get_run(self, run_id: str, *, include_details: bool = False) -> dict[str, Any] | None:
        with self._lock, self._connect() as db:
            row = db.execute("SELECT * FROM runs WHERE id = ?", (run_id,)).fetchone()
        if row is None:
            return None
        events = self.get_events(run_id) if include_details else None
        return self._row_to_dict(row, include_details=include_details, events=events)

    def list_runs(
        self,
        *,
        limit: int = 50,
        before: str | None = None,
        state: str | None = None,
        kind: str | None = None,
    ) -> list[dict[str, Any]]:
        clauses: list[str] = []
        params: list[Any] = []
        if state:
            clauses.append("state = ?")
            params.append(state)
        if kind:
            clauses.append("kind = ?")
            params.append(kind)
        if before:
            clauses.append("created_at < ?")
            params.append(before)
        where = f"WHERE {' AND '.join(clauses)}" if clauses else ""
        params.append(max(1, min(200, int(limit))))
        with self._lock, self._connect() as db:
            rows = db.execute(
                f"SELECT * FROM runs {where} ORDER BY created_at DESC LIMIT ?",
                params,
            ).fetchall()
        return [self._row_to_dict(r, include_details=False) for r in rows]

    def latest_run(self) -> dict[str, Any] | None:
        runs = self.list_runs(limit=1)
        return runs[0] if runs else None

    def active_run_snapshots(self) -> list[str]:
        with self._lock, self._connect() as db:
            rows = db.execute(
                "SELECT rev FROM runs WHERE state IN ('queued', 'running') AND rev IS NOT NULL"
            ).fetchall()
        return [str(r["rev"]) for r in rows if r["rev"]]

    def prune_runs(self, *, keep_last: int = 50, max_age_days: int = 30) -> int:
        """Remove old terminal run logs and events while retaining the latest `keep_last` runs."""
        from datetime import timedelta

        cutoff = (datetime.now(UTC) - timedelta(days=max(0, int(max_age_days)))).isoformat()
        with self._lock, self._connect() as db:
            keep_rows = db.execute(
                "SELECT id FROM runs ORDER BY created_at DESC LIMIT ?",
                (max(0, int(keep_last)),),
            ).fetchall()
            keep_ids = {r["id"] for r in keep_rows}
            candidates = db.execute(
                "SELECT id FROM runs WHERE state NOT IN ('queued', 'running') AND created_at < ?",
                (cutoff,),
            ).fetchall()
            to_delete = [r["id"] for r in candidates if r["id"] not in keep_ids]
            for rid in to_delete:
                db.execute("DELETE FROM runs WHERE id = ?", (rid,))
                self.log_path(rid).unlink(missing_ok=True)
            return len(to_delete)
