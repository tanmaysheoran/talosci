from __future__ import annotations

import random
import time
from collections.abc import Callable, Iterator
from contextlib import contextmanager
from dataclasses import dataclass, fields
from datetime import UTC, datetime
from email.utils import parsedate_to_datetime
from threading import Event, Lock

from talos_ci.remote.negotiation import ByteBudget, CapacityError

MAX_RETRIES = 2


class TransferCancelled(RuntimeError):
    pass


class TransferTimeout(RuntimeError):
    pass


@dataclass(frozen=True, slots=True)
class TransferPolicy:
    connect_seconds: float = 10
    read_seconds: float = 60
    write_seconds: float = 60
    pool_seconds: float = 10
    confirm_seconds: float = 300
    request_seconds: float = 900
    operation_seconds: float = 6 * 60 * 60
    backoff_seconds: float = 0.25
    backoff_ceiling_seconds: float = 4
    retry_after_ceiling_seconds: float = 60
    retries: int = MAX_RETRIES

    def __post_init__(self) -> None:
        if type(self.retries) is not int or not 0 <= self.retries <= MAX_RETRIES:
            raise ValueError(f"Transfer retries must be between 0 and {MAX_RETRIES}.")
        for field in fields(self):
            if field.name != "retries" and not 0 < getattr(self, field.name) < float("inf"):
                raise ValueError(f"Transfer policy {field.name} must be positive and finite.")

    def timeouts(
        self, remaining: float, *, confirming: bool = False
    ) -> tuple[float, float, float, float]:
        ceiling = max(remaining, 0.001)
        read = self.confirm_seconds if confirming else self.read_seconds
        return (
            min(self.connect_seconds, ceiling),
            min(read, ceiling),
            min(self.write_seconds, ceiling),
            min(self.pool_seconds, ceiling),
        )


def retry_after_seconds(value: str | None, now: datetime | None = None) -> float | None:
    if value is None or len(value) > 64:
        return None
    value = value.strip()
    if value.isascii() and value.isdigit():
        return float(value)
    try:
        when = parsedate_to_datetime(value)
    except (TypeError, ValueError, OverflowError):
        return None
    if when.tzinfo is None:
        when = when.replace(tzinfo=UTC)
    return max(0.0, (when - (now or datetime.now(UTC))).total_seconds())


class Deadline:
    def __init__(self, expires: float, clock: Callable[[], float], cancelled: Event) -> None:
        self._expires = expires
        self._clock = clock
        self._cancelled = cancelled

    @property
    def remaining(self) -> float:
        return self._expires - self._clock()

    def check(self) -> None:
        if self._cancelled.is_set():
            raise TransferCancelled("Transfer was cancelled.")
        if self.remaining <= 0:
            raise TransferTimeout("Transfer exceeded its time budget.")


class TransferControl:
    def __init__(
        self,
        policy: TransferPolicy,
        *,
        clock: Callable[[], float] = time.monotonic,
        jitter: Callable[[float, float], float] = random.uniform,
        wait: Callable[[float], bool] | None = None,
    ) -> None:
        self.policy = policy
        self._clock = clock
        self._jitter = jitter
        self._cancelled = Event()
        self._wait = wait or self._cancelled.wait
        self._slot = Lock()
        self._expires = clock() + policy.operation_seconds

    @property
    def cancelled(self) -> bool:
        return self._cancelled.is_set()

    def cancel(self) -> None:
        self._cancelled.set()

    @contextmanager
    def exchange(self) -> Iterator[Deadline]:
        if not self._slot.acquire(blocking=False):
            raise CapacityError("busy", "Another transfer request is already active.")
        try:
            expires = min(self._clock() + self.policy.request_seconds, self._expires)
            deadline = Deadline(expires, self._clock, self._cancelled)
            deadline.check()
            yield deadline
        finally:
            self._slot.release()

    def pause(self, attempt: int, retry_after: float | None, deadline: Deadline) -> bool:
        policy = self.policy
        if attempt >= policy.retries:
            return False
        if retry_after is not None and retry_after > policy.retry_after_ceiling_seconds:
            return False
        backoff = min(policy.backoff_seconds * 2**attempt, policy.backoff_ceiling_seconds)
        delay = max(self._jitter(backoff / 2, backoff), retry_after or 0)
        if delay >= deadline.remaining:
            return False
        self._wait(delay)
        deadline.check()
        return True


class Reservation:
    def __init__(self, budget: ByteBudget) -> None:
        self._budget = budget
        self._size = 0

    def reserve(self, size: int, *, allow_oversized: bool = False) -> None:
        if self._size:
            raise ValueError("Transfer reservation is already active.")
        self._budget.reserve(size, allow_oversized=allow_oversized)
        self._size = size

    def close(self) -> None:
        size, self._size = self._size, 0
        if size:
            self._budget.release(size)
