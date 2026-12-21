"""Shared WAL-mode SQLite connection and timestamp helpers for server stores."""

from __future__ import annotations

import sqlite3
from contextlib import contextmanager
from datetime import UTC, datetime
from pathlib import Path
from threading import RLock


def now_iso() -> str:
    return datetime.now(UTC).isoformat()


class SqliteStore:
    """Thread-safe WAL-mode SQLite store base with foreign keys enabled."""

    db_path: Path
    _lock: RLock

    def _init_store(self, db_path: Path) -> None:
        self.db_path = Path(db_path).resolve()
        self._lock = RLock()
        self.db_path.parent.mkdir(parents=True, exist_ok=True)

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
