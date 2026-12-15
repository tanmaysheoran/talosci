"""Production HTTP security headers and sliding-window rate limiter."""

from __future__ import annotations

import threading
import time
from collections import deque

from fastapi import Request, Response


class SlidingWindowRateLimiter:
    """In-memory per-IP sliding-window rate limiter protecting auth endpoints and write bursts."""

    def __init__(self) -> None:
        self._buckets: dict[tuple[str, str], deque[float]] = {}
        self._lock = threading.Lock()

    def allow(self, key: str, bucket: str, *, limit: int, window_s: float) -> tuple[bool, int]:
        now = time.monotonic()
        cutoff = now - window_s
        with self._lock:
            q = self._buckets.setdefault((key, bucket), deque())
            while q and q[0] <= cutoff:
                q.popleft()
            if len(q) >= limit:
                retry_after = max(1, int(window_s - (now - q[0])))
                return False, retry_after
            q.append(now)
            # Periodic cleanup to avoid unbounded memory growth on long-lived servers
            if len(self._buckets) > 4096:
                stale = [k for k, v in self._buckets.items() if not v or v[-1] <= cutoff]
                for k in stale[:1024]:
                    self._buckets.pop(k, None)
            return True, 0


def client_ip(request: Request) -> str:
    fwd = request.headers.get("x-forwarded-for")
    if fwd:
        first = fwd.split(",", 1)[0].strip()
        if first:
            return first
    return request.client.host if request.client else "unknown"


def apply_security_headers(request: Request, response: Response) -> None:
    response.headers.setdefault("X-Content-Type-Options", "nosniff")
    response.headers.setdefault("X-Frame-Options", "DENY")
    response.headers.setdefault("Referrer-Policy", "same-origin")
    proto = request.headers.get("x-forwarded-proto") or request.url.scheme
    if proto == "https":
        response.headers.setdefault("Strict-Transport-Security", "max-age=31536000; includeSubDomains")
