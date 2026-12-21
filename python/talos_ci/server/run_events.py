from __future__ import annotations

import asyncio
import logging
import threading
import time
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any

from talos_ci.server.run_store import RunStore

from .run_policy import _now_iso

logger=logging.getLogger(__name__)
@dataclass
class ActiveJob:
    id: str
    repo: str
    root: Path
    profile: str
    actor: str
    store: RunStore
    state: str = "queued"
    cancel_event: threading.Event = field(default_factory=threading.Event)
    changed: asyncio.Event = field(default_factory=asyncio.Event)

    def publish(self, kind: str, meta: dict[str, Any], message: str | None = None) -> dict[str, Any]:
        if message is None and kind in {"cache_hit", "computed"}:
            message = (
                f'{meta["stage"]}: {kind.replace("_", " ")} '
                f'({meta["wall_seconds"] * 1000:.1f} ms, {meta["atr_units"]:.4f} AU)'
            )
        level = "error" if kind == "error" else "stage" if meta.get("stage") else kind
        msg = message or f'{meta.get("stage", "Pipeline")}: {kind.replace("_", " ")}'
        event = self.store.append_event(
            self.id,
            {
                "type": kind,
                "level": level,
                "message": msg,
                "timestamp": _now_iso(),
                "meta": meta,
            },
        )
        if kind not in {"output", "telemetry"}:
            self.store.append_log(self.id, f"[{level}] {msg}")
        self.changed.set()
        return event


class _TelemetryEmitter:

    def __init__(
        self,
        job: ActiveJob,
        loop: asyncio.AbstractEventLoop,
        *,
        min_interval_s: float = 0.4,
    ) -> None:
        self._job = job
        self._loop = loop
        self._min_interval_s = min_interval_s
        self._lock = threading.Lock()
        self._last_sent = 0.0
        self._pending: dict[str, Any] | None = None

    def emit(self, payload: dict[str, Any]) -> None:
        now = time.monotonic()
        to_send: dict[str, Any] | None = None
        with self._lock:
            if self._pending is not None:
                merged = {**self._pending, **payload}
                if "residuals" in self._pending and "residuals" in payload:
                    merged["residuals"] = {**self._pending["residuals"], **payload["residuals"]}
                self._pending = merged
            else:
                self._pending = dict(payload)
            if (now - self._last_sent) >= self._min_interval_s:
                to_send = self._pending
                self._pending = None
                self._last_sent = now
        if to_send is not None:
            self._write(to_send)

    def flush(self) -> None:
        to_send: dict[str, Any] | None = None
        with self._lock:
            if self._pending is not None:
                to_send = self._pending
                self._pending = None
                self._last_sent = time.monotonic()
        if to_send is not None:
            self._write(to_send)

    def _write(self, payload: dict[str, Any]) -> None:
        it = payload.get("iteration")
        msg = f"Telemetry iter={it}" if it is not None else "Telemetry update"
        self._job.store.append_event(
            self._job.id,
            {
                "type": "telemetry",
                "level": "telemetry",
                "message": msg,
                "timestamp": _now_iso(),
                "meta": payload,
            },
        )
        self._loop.call_soon_threadsafe(self._job.changed.set)


class _LogBatcher:

    def __init__(
        self,
        job: ActiveJob,
        loop: asyncio.AbstractEventLoop,
        *,
        max_lines: int = 25,
        flush_interval_s: float = 0.1,
    ) -> None:
        self._job = job
        self._loop = loop
        self._max_lines = max_lines
        self._flush_interval_s = flush_interval_s
        self._buf: list[str] = []
        self._lock = threading.Lock()
        self._last_flush = time.monotonic()

    def write(self, line: str) -> None:
        clean = line.rstrip("\r\n")
        if not clean:
            return
        self._job.store.append_log(self._job.id, clean)
        chunk_to_send: str | None = None
        with self._lock:
            self._buf.append(clean)
            now = time.monotonic()
            if len(self._buf) >= self._max_lines or (now - self._last_flush) >= self._flush_interval_s:
                chunk_to_send = "\n".join(self._buf)
                self._buf.clear()
                self._last_flush = now
        if chunk_to_send:
            self._job.store.append_event(
                self._job.id,
                {
                    "type": "output",
                    "level": "output",
                    "message": chunk_to_send,
                    "timestamp": _now_iso(),
                    "meta": {},
                },
            )
            self._loop.call_soon_threadsafe(self._job.changed.set)

    def flush(self) -> None:
        chunk_to_send: str | None = None
        with self._lock:
            if self._buf:
                chunk_to_send = "\n".join(self._buf)
                self._buf.clear()
                self._last_flush = time.monotonic()
        if chunk_to_send:
            self._job.store.append_event(
                self._job.id,
                {
                    "type": "output",
                    "level": "output",
                    "message": chunk_to_send,
                    "timestamp": _now_iso(),
                    "meta": {},
                },
            )
            self._loop.call_soon_threadsafe(self._job.changed.set)


