from __future__ import annotations

import logging
from collections.abc import Callable, Iterator
from contextlib import contextmanager
from time import perf_counter

import anyio
from fastapi import APIRouter, Request, Response
from starlette.concurrency import run_in_threadpool
from starlette.requests import ClientDisconnect
from starlette.types import Receive, Scope, Send

from talos_ci._native import NativeRepo
from talos_ci.remote.frames import MEDIA_TYPE, EncodedPage, Operation, PageReader
from talos_ci.remote.negotiation import (
    PROBE,
    PROTOCOL_LIMITS,
    READ,
    SUBSET,
    WRITE,
    ByteBudget,
    CapacityError,
    ControlBody,
    LimitError,
    Outcome,
    TransferError,
    encode_outcomes,
    encode_probe,
    parse_probe_request,
    parse_read_request,
)
from talos_ci.server import transfer_limits
from talos_ci.server.auth import CurrentUser, require_repo_role
from talos_ci.server.projects import Repository
from talos_ci.server.settings import ServerSettings
from talos_ci.server.transfer_limits import RETRY_AFTER_SECONDS, TransferSlot, rejection
from talos_ci.server.transfer_store import (
    PageChanged,
    load_page,
    plan_page,
    probe_keys,
    store_page,
)

router = APIRouter(prefix="/v1/repos/{repo}/transfer", tags=["transfer"])
logger = logging.getLogger(__name__)

CONTROL_TYPE = "application/json"
CONTROL_SECONDS = 15.0
BODY_SECONDS = 300.0
IDLE_SECONDS = 30.0
SEND_SECONDS = 300.0
SEND_BYTES = 256 * 1024
READ_ATTEMPTS = 3
_REQUIRED_METHODS = {
    PROBE: ("_stored_lengths",),
    READ: ("_stored_lengths", "_export_verified_blob"),
    WRITE: ("has_raw_blob", "export_raw_blob", "import_raw_blob", "_confirm_raw_blobs"),
}


def capabilities(settings: ServerSettings) -> list[str]:
    if settings.mode != "server":
        return []
    enabled = [
        name
        for name, methods in _REQUIRED_METHODS.items()
        if name in settings.transfer_capabilities
        and all(callable(getattr(NativeRepo, method, None)) for method in methods)
    ]
    if (
        settings.group_install
        and WRITE in enabled
        and not callable(getattr(NativeRepo, "_install_chunk_page", None))
    ):
        enabled.remove(WRITE)
    if SUBSET in settings.transfer_capabilities and PROBE in enabled and READ in enabled:
        enabled.append(SUBSET)
    return enabled


class _Phases:
    def __init__(self, request: Request, operation: str) -> None:
        self._operation = operation
        self._last = perf_counter()
        self._seconds = {
            "authenticate": getattr(request.state, "authentication_seconds", 0.0),
            "open": getattr(request.state, "repository_seconds", 0.0),
        }

    def mark(self, phase: str) -> None:
        now = perf_counter()
        self._seconds[phase] = self._seconds.get(phase, 0.0) + now - self._last
        self._last = now

    def report(self, items: int, size: int) -> None:
        if logger.isEnabledFor(logging.DEBUG):
            timings = " ".join(f"{name}={value:.6f}" for name, value in self._seconds.items())
            logger.debug(
                "transfer %s items=%d bytes=%d %s", self._operation, items, size, timings
            )


class PageResponse(Response):
    media_type = MEDIA_TYPE

    def __init__(self, page: EncodedPage, items: int, slot: TransferSlot, phases: _Phases) -> None:
        super().__init__()
        self.headers["Content-Length"] = str(page.size)
        self._page: EncodedPage | None = page
        self._items = items
        self._slot = slot
        self._phases = phases

    async def __call__(self, scope: Scope, receive: Receive, send: Send) -> None:
        try:
            page = self._page
            if page is None:
                raise RuntimeError("Transfer page was already sent.")
            with anyio.fail_after(SEND_SECONDS):
                await self._deliver(page, send)
            self._phases.mark("transmit")
            self._phases.report(self._items, page.size)
        finally:
            self._page = None
            self._slot.close()

    async def _deliver(self, page: EncodedPage, send: Send) -> None:
        async def emit(message: dict) -> None:
            with anyio.fail_after(IDLE_SECONDS):
                await send(message)

        await emit(
            {
                "type": "http.response.start",
                "status": self.status_code,
                "headers": self.raw_headers,
            }
        )
        for piece in page:
            for start in range(0, len(piece), SEND_BYTES):
                part = piece[start : start + SEND_BYTES]
                await emit({"type": "http.response.body", "body": part, "more_body": True})
        await emit({"type": "http.response.body", "body": b"", "more_body": False})


@contextmanager
def _protocol_errors() -> Iterator[None]:
    try:
        yield
    except CapacityError as exc:
        headers = {"Retry-After": str(RETRY_AFTER_SECONDS)}
        raise rejection(429, exc.code, exc.index, headers=headers) from None
    except LimitError as exc:
        raise rejection(413, exc.code, exc.index) from None
    except TransferError as exc:
        raise rejection(422, exc.code, exc.index) from None


def _require_capability(request: Request, name: str) -> None:
    if name not in capabilities(request.app.state.projects.settings):
        raise rejection(404, "capability_disabled")


def _require_media(request: Request, expected: str) -> None:
    media_type = request.headers.get("content-type", "").partition(";")[0].strip().lower()
    if media_type != expected:
        raise rejection(415, "unsupported_media_type")
    encodings = request.headers.getlist("content-encoding")
    if any(value.strip().lower() != "identity" for value in encodings):
        raise rejection(415, "unsupported_encoding")


def _declared_length(request: Request, ceiling: int, code: str) -> int | None:
    value = request.headers.get("content-length")
    if value is None:
        return None
    if not (value.isascii() and value.isdigit()):
        raise rejection(400, "invalid_length")
    digits = value.lstrip("0") or "0"
    if len(digits) > len(str(ceiling)) or int(digits) > ceiling:
        raise LimitError(code, "Transfer request body is too large.")
    return int(digits)


async def _receive(
    request: Request, feed: Callable[[bytes], None], ceiling: int, code: str, seconds: float
) -> None:
    received = 0
    parts = request.stream()
    try:
        with anyio.fail_after(seconds):
            while True:
                with anyio.fail_after(IDLE_SECONDS):
                    part = await anext(parts, None)
                if part is None:
                    return
                received += len(part)
                if received > ceiling:
                    raise LimitError(code, "Transfer request body is too large.")
                feed(part)
    except TimeoutError:
        raise rejection(408, "body_timeout") from None
    except ClientDisconnect:
        raise rejection(400, "disconnected") from None


async def _control_body(request: Request) -> bytes:
    ceiling = PROTOCOL_LIMITS.max_control_bytes
    _declared_length(request, ceiling, "control_too_large")
    body = ControlBody()
    await _receive(request, body.feed, ceiling, "control_too_large", CONTROL_SECONDS)
    return body.finish()


@router.post("/probe")
async def probe(repository: Repository, request: Request) -> Response:
    phases = _Phases(request, "probe")
    _require_capability(request, PROBE)
    _require_media(request, CONTROL_TYPE)
    with _protocol_errors():
        slot = await transfer_limits.gate.enter(repository.root)
        try:
            phases.mark("wait")
            body = await _control_body(request)
            keys = parse_probe_request(body)
            phases.mark("body")
            present = await run_in_threadpool(probe_keys, repository, keys)
            phases.mark("store")
            answer = encode_probe(present)
            phases.mark("serialize")
        finally:
            slot.close()
    phases.report(len(keys), len(body))
    return Response(answer, media_type=CONTROL_TYPE)


@router.post("/read")
async def read(repository: Repository, request: Request) -> Response:
    phases = _Phases(request, "read")
    _require_capability(request, READ)
    _require_media(request, CONTROL_TYPE)
    with _protocol_errors():
        slot = await transfer_limits.gate.enter(repository.root)
        try:
            phases.mark("wait")
            keys = parse_read_request(await _control_body(request))
            phases.mark("body")
            for _ in range(READ_ATTEMPTS):
                plan = await run_in_threadpool(plan_page, repository, keys)
                phases.mark("plan")
                await slot.reserve(plan.size)
                phases.mark("wait")
                try:
                    page = await run_in_threadpool(load_page, repository, plan)
                except PageChanged:
                    slot.release_bytes()
                    continue
                phases.mark("store")
                return PageResponse(page, len(plan.members), slot, phases)
            headers = {"Retry-After": str(RETRY_AFTER_SECONDS)}
            raise rejection(503, "storage_changed", headers=headers)
        except BaseException:
            slot.close()
            raise


@router.post("/write")
async def write(
    repo: str, repository: Repository, request: Request, user: CurrentUser
) -> Response:
    phases = _Phases(request, "write")
    await run_in_threadpool(require_repo_role, request, user, repo, "write")
    _require_capability(request, WRITE)
    _require_media(request, MEDIA_TYPE)

    def install(records) -> list[Outcome]:
        require_repo_role(request, user, repo, "write")
        grouped = request.app.state.projects.settings.group_install
        return store_page(repository, records, grouped=grouped)

    with _protocol_errors():
        ceiling = PROTOCOL_LIMITS.max_body_bytes
        declared = _declared_length(request, ceiling, "body_too_large")
        size = ceiling if declared is None else max(declared, 1)
        slot = await transfer_limits.gate.enter(repository.root, writer=True)
        try:
            await slot.reserve(size)
            phases.mark("wait")
            with PageReader(Operation.WRITE, budget=ByteBudget(ceiling)) as reader:
                await _receive(request, reader.feed, size, "body_too_large", BODY_SECONDS)
                page = reader.finish()
                phases.mark("body")
                outcomes = await run_in_threadpool(install, page.records)
                phases.mark("store")
            answer = encode_outcomes(outcomes)
            phases.mark("serialize")
        finally:
            slot.close()
    phases.report(len(outcomes), size)
    return Response(answer, media_type=CONTROL_TYPE)
