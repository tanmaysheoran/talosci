from __future__ import annotations

from collections.abc import Callable
from dataclasses import dataclass
from pathlib import Path
from threading import Lock

import anyio
from fastapi import HTTPException

from talos_ci.remote.negotiation import MAX_IN_FLIGHT_BYTES, CapacityError

SERVICE_PAGES = 8
SERVICE_BYTES = 128 * 1024 * 1024
SERVICE_WAITERS = 16
REPOSITORY_PAGES = 2
REPOSITORY_WRITERS = 1
WAIT_SECONDS = 5.0
POLL_SECONDS = 0.02
RETRY_AFTER_SECONDS = 1


def rejection(
    status: int,
    code: str,
    index: int | None = None,
    *,
    message: str | None = None,
    headers: dict[str, str] | None = None,
) -> HTTPException:
    detail: dict[str, str | int] = {"code": code}
    if index is not None:
        detail["index"] = index
    if message is not None:
        detail["message"] = message
    return HTTPException(status, detail=detail, headers=headers)


@dataclass(slots=True)
class _RepositoryUsage:
    pages: int = 0
    writers: int = 0
    reserved: int = 0
    draining: TransferSlot | None = None


class TransferSlot:
    def __init__(self, gate: TransferGate, root: Path, writer: bool) -> None:
        self._gate = gate
        self.root = root
        self.writer = writer
        self.reserved = 0
        self.closed = False

    async def reserve(self, size: int) -> None:
        await self._gate.wait_for(lambda: self._gate.try_reserve(self, size))

    def release_bytes(self) -> None:
        self._gate.release_bytes(self)

    def close(self) -> None:
        self._gate.leave(self)


class TransferGate:
    def __init__(
        self,
        *,
        service_pages: int = SERVICE_PAGES,
        service_bytes: int = SERVICE_BYTES,
        service_waiters: int = SERVICE_WAITERS,
        repository_pages: int = REPOSITORY_PAGES,
        repository_writers: int = REPOSITORY_WRITERS,
        repository_bytes: int = MAX_IN_FLIGHT_BYTES,
        wait_seconds: float = WAIT_SECONDS,
    ) -> None:
        self._service_pages = service_pages
        self._service_bytes = service_bytes
        self._service_waiters = service_waiters
        self._repository_pages = repository_pages
        self._repository_writers = repository_writers
        self._repository_bytes = repository_bytes
        self._wait_seconds = wait_seconds
        self._lock = Lock()
        self._repositories: dict[Path, _RepositoryUsage] = {}
        self._pages = 0
        self._reserved = 0
        self._waiting = 0

    @property
    def usage(self) -> tuple[int, int, int]:
        with self._lock:
            return self._pages, self._reserved, self._waiting

    async def enter(self, root: Path, *, writer: bool = False) -> TransferSlot:
        slot = TransferSlot(self, root, writer)
        await self.wait_for(lambda: self._try_enter(slot))
        return slot

    async def wait_for(self, attempt: Callable[[], bool]) -> None:
        if attempt():
            return
        with self._lock:
            if self._waiting >= self._service_waiters:
                raise CapacityError("capacity", "Transfer service is busy.")
            self._waiting += 1
        try:
            deadline = anyio.current_time() + self._wait_seconds
            while anyio.current_time() < deadline:
                await anyio.sleep(POLL_SECONDS)
                if attempt():
                    return
            raise CapacityError("capacity", "Transfer service is busy.")
        finally:
            with self._lock:
                self._waiting -= 1

    def _try_enter(self, slot: TransferSlot) -> bool:
        with self._lock:
            usage = self._repositories.get(slot.root) or _RepositoryUsage()
            if self._pages >= self._service_pages or usage.pages >= self._repository_pages:
                return False
            if slot.writer and usage.writers >= self._repository_writers:
                return False
            self._repositories[slot.root] = usage
            self._pages += 1
            usage.pages += 1
            usage.writers += slot.writer
            return True

    def try_reserve(self, slot: TransferSlot, size: int) -> bool:
        if size < 1 or slot.reserved:
            raise ValueError("Transfer slot needs one positive reservation.")
        with self._lock:
            if slot.closed:
                raise ValueError("Transfer slot is closed.")
            usage = self._repositories[slot.root]
            if usage.draining not in (None, slot):
                return False
            if usage.reserved and usage.reserved + size > self._repository_bytes:
                if size > self._repository_bytes:
                    usage.draining = slot
                return False
            if self._reserved and self._reserved + size > self._service_bytes:
                return False
            usage.draining = None
            usage.reserved += size
            self._reserved += size
            slot.reserved = size
            return True

    def release_bytes(self, slot: TransferSlot) -> None:
        with self._lock:
            self._release_bytes(slot)

    def _release_bytes(self, slot: TransferSlot) -> None:
        if slot.reserved:
            self._repositories[slot.root].reserved -= slot.reserved
            self._reserved -= slot.reserved
            slot.reserved = 0

    def leave(self, slot: TransferSlot) -> None:
        with self._lock:
            if slot.closed:
                return
            slot.closed = True
            self._release_bytes(slot)
            usage = self._repositories[slot.root]
            if usage.draining is slot:
                usage.draining = None
            self._pages -= 1
            usage.pages -= 1
            usage.writers -= slot.writer
            if not usage.pages:
                del self._repositories[slot.root]


gate = TransferGate()
