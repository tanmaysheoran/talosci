from __future__ import annotations

import json
import re
from collections.abc import Callable, Iterable, Iterator, Sequence
from contextlib import closing, contextmanager
from http import HTTPStatus
from io import BytesIO
from typing import TYPE_CHECKING, Any, Protocol, TypeVar

import httpx

from talos_ci.remote.frames import (
    MEDIA_TYPE,
    EncodedPage,
    Operation,
    Page,
    PageReader,
    Record,
    encode_page,
)
from talos_ci.remote.http import RemoteHttpError
from talos_ci.remote.negotiation import (
    PROTOCOL_LIMITS,
    ByteBudget,
    ControlError,
    FrameError,
    Key,
    LimitError,
    Limits,
    Negotiated,
    Outcome,
    TransferError,
    checked_keys,
    encode_probe_request,
    encode_read_request,
    negotiate,
    parse_outcomes,
    parse_probe,
)
from talos_ci.remote.scheduling import (
    Deadline,
    Reservation,
    TransferCancelled,
    TransferControl,
    TransferPolicy,
    TransferTimeout,
    retry_after_seconds,
)

if TYPE_CHECKING:
    from talos_ci.remote.http import HttpRemoteBackend

JSON_TYPE = "application/json"
PROBE_PATH = "transfer/probe"
READ_PATH = "transfer/read"
WRITE_PATH = "transfer/write"
MAX_METADATA_BYTES = 4 * 1024 * 1024
MAX_ERROR_BYTES = 8 * 1024
MAX_BLOB_BYTES = 64 * 1024 * 1024
RETRY_STATUSES = frozenset({429, 502, 503, 504})
_EMPTY_REQUEST_BYTES = len(b'{"version":1,"keys":[]}')
_KEY_ROW_BYTES = len(b'["",""],') + 64
_CODE = re.compile(r"[a-z][a-z0-9_]{0,63}\Z")
_T = TypeVar("_T")


class BatchUnavailable(RuntimeError):
    pass


class TransferUnavailable(RuntimeError):
    pass


class WriteUncertain(RuntimeError):
    pass


class BatchHttpError(RemoteHttpError):
    def __init__(
        self,
        status_code: int,
        detail: str,
        *,
        origin: str = "",
        code: str | None = None,
        index: int | None = None,
        key: Key | None = None,
        retry_after: float | None = None,
    ) -> None:
        super().__init__(status_code, detail, origin=origin)
        self.code = code
        self.index = index
        self.key = key
        self.retry_after = retry_after


class MissingContent(BatchHttpError):
    pass


class ImmutableConflict(BatchHttpError):
    pass


class SingleRequired(BatchHttpError):
    pass


class _Held(Protocol):
    def close(self) -> None: ...


def _error_type(status: int, path: str, code: str | None, index: int | None) -> type:
    if (status, path, code) == (404, READ_PATH, "missing"):
        return MissingContent
    if (status, path, code) == (409, WRITE_PATH, "immutable_conflict") and index is not None:
        return ImmutableConflict
    if (status, path, code, index) == (413, READ_PATH, "single_required", 0):
        return SingleRequired
    return BatchHttpError


def _declared_length(response: httpx.Response) -> int | None:
    value = response.headers.get("content-length", "")
    return int(value) if value.isascii() and value.isdigit() and len(value) <= 20 else None


def _check_encoding(response: httpx.Response) -> None:
    if response.headers.get("content-encoding", "identity").strip().lower() != "identity":
        raise ControlError("invalid_encoding", "Transfer response must not be compressed.")


def _check_media(response: httpx.Response, expected: str) -> None:
    media = response.headers.get("content-type", "").partition(";")[0].strip().lower()
    if media != expected:
        raise ControlError("invalid_media_type", "Transfer response has the wrong media type.")


def _read_bounded(response: httpx.Response, ceiling: int, deadline: Deadline) -> bytes:
    declared = _declared_length(response)
    if declared is not None and declared > ceiling:
        raise LimitError("control_too_large", "Transfer control body is too large.")
    body = bytearray()
    for part in response.iter_bytes():
        deadline.check()
        if len(part) > ceiling - len(body):
            raise LimitError("control_too_large", "Transfer control body is too large.")
        body += part
    return bytes(body)


def _paced(parts: Iterable[bytes], deadline: Deadline) -> Iterator[bytes]:
    for part in parts:
        deadline.check()
        yield part


def _request_end(keys: Sequence[Key], start: int, maximum: int, limits: Limits) -> int:
    size = _EMPTY_REQUEST_BYTES - 1
    stop = min(len(keys), start + maximum)
    for index in range(start, stop):
        size += _KEY_ROW_BYTES + len(keys[index].kind)
        if size > limits.max_control_bytes:
            return index
    return stop


def _unavailable(exc: httpx.HTTPError) -> TransferUnavailable:
    error = TransferUnavailable(f"Could not reach Talos server: {type(exc).__name__}.")
    error.__cause__ = None if isinstance(exc, httpx.LocalProtocolError) else exc
    error.__suppress_context__ = True
    return error


class _Channel:
    def __init__(self, backend: HttpRemoteBackend, control: TransferControl) -> None:
        self.control = control
        self._backend = backend

    @contextmanager
    def open(
        self,
        method: str,
        path: str,
        deadline: Deadline,
        *,
        keys: Sequence[Key] = (),
        accept: str | None = None,
        media: str | None = None,
        content: bytes | Iterator[bytes] | None = None,
        size: int | None = None,
        confirming: bool = False,
    ) -> Iterator[httpx.Response]:
        backend = self._backend
        headers = {"Authorization": f"Bearer {backend.token}", "Accept-Encoding": "identity"}
        if accept is not None:
            headers["Accept"] = accept
        if media is not None:
            headers["Content-Type"] = media
        if size is not None:
            headers["Content-Length"] = str(size)
        with backend.client.stream(
            method,
            f"{backend.base}/{path}" if path else backend.base,
            headers=headers,
            content=content,
            follow_redirects=False,
            timeout=self.control.policy.timeouts(deadline.remaining, confirming=confirming),
        ) as response:
            deadline.check()
            if response.status_code != 200:
                raise self._failure(response, path, keys, deadline)
            _check_encoding(response)
            if accept is not None:
                _check_media(response, accept)
            yield response

    def _failure(
        self, response: httpx.Response, path: str, keys: Sequence[Key], deadline: Deadline
    ) -> BatchHttpError:
        status = response.status_code
        detail: Any = None
        try:
            _check_encoding(response)
            value = json.loads(_read_bounded(response, MAX_ERROR_BYTES, deadline))
            detail = value.get("detail") if isinstance(value, dict) else None
        except (httpx.HTTPError, TransferTimeout, ValueError, RecursionError):
            pass
        code = index = None
        if isinstance(detail, dict):
            named, position = detail.get("code"), detail.get("index")
            code = named if type(named) is str and _CODE.fullmatch(named) else None
            index = position if type(position) is int and 0 <= position < len(keys) else None
        try:
            message = code or HTTPStatus(status).phrase
        except ValueError:
            message = "Request failed"
        if type(detail) is str and detail:
            safe = detail.replace(self._backend.token, "[redacted]")[:500]
            message = "".join(char if char.isprintable() else " " for char in safe)
        return _error_type(status, path, code, index)(
            status,
            message,
            origin=self._backend.origin,
            code=code,
            index=index,
            key=None if index is None else keys[index],
            retry_after=retry_after_seconds(response.headers.get("retry-after")),
        )

    def retrying(self, call: Callable[[Deadline], _T]) -> _T:
        with self.control.exchange() as deadline:
            attempt = 0
            while True:
                retry_after = None
                try:
                    return call(deadline)
                except BatchHttpError as exc:
                    if exc.status_code not in RETRY_STATUSES:
                        raise
                    retry_after = exc.retry_after
                    failure: Exception = exc
                except FrameError as exc:
                    if exc.code != "truncated":
                        raise
                    failure = exc
                except (
                    httpx.TimeoutException,
                    httpx.NetworkError,
                    httpx.RemoteProtocolError,
                ) as exc:
                    failure = _unavailable(exc)
                except httpx.HTTPError as exc:
                    raise _unavailable(exc)
                if not self.control.pause(attempt, retry_after, deadline):
                    raise failure
                attempt += 1

    def exchange_json(
        self, method: str, path: str, ceiling: int, keys: Sequence[Key] = (), body=None
    ) -> bytes:
        def attempt(deadline: Deadline) -> bytes:
            media = None if body is None else JSON_TYPE
            with self.open(
                method, path, deadline, keys=keys, accept=JSON_TYPE, media=media, content=body
            ) as response:
                return _read_bounded(response, ceiling, deadline)

        return self.retrying(attempt)

    def read_page(
        self, keys: Sequence[Key], limits: Limits, budget: ByteBudget
    ) -> tuple[_Held, Page]:
        body = encode_read_request(keys, limits)

        def attempt(deadline: Deadline) -> tuple[_Held, Page]:
            reader = PageReader(Operation.READ, limits, expected=keys, budget=budget)
            try:
                with self.open(
                    "POST",
                    READ_PATH,
                    deadline,
                    keys=keys,
                    accept=MEDIA_TYPE,
                    media=JSON_TYPE,
                    content=body,
                ) as response:
                    for part in response.iter_bytes():
                        deadline.check()
                        reader.feed(part)
                    page = reader.finish()
            except BaseException:
                reader.close()
                raise
            return reader, page

        return self.retrying(attempt)

    def read_single(self, key: Key, more: bool, budget: ByteBudget) -> tuple[_Held, Page]:
        path = self._backend.blob_path(key.backend_key)

        def attempt(deadline: Deadline) -> tuple[_Held, Page]:
            credit = Reservation(budget)
            try:
                with self.open("GET", path, deadline) as response:
                    payload = self._read_blob(response, credit, deadline)
            except BaseException:
                credit.close()
                raise
            return credit, Page(Operation.READ, (Record(key, payload),), more)

        try:
            return self.retrying(attempt)
        except BatchHttpError as exc:
            if exc.status_code == 404:
                raise FileNotFoundError(key.backend_key) from exc
            raise

    def _read_blob(
        self, response: httpx.Response, credit: Reservation, deadline: Deadline
    ) -> bytes:
        declared = _declared_length(response)
        if declared == 0:
            raise FrameError("empty_payload", "Transfer record has no payload.", 0)
        ceiling = MAX_BLOB_BYTES if declared is None else declared
        if ceiling > MAX_BLOB_BYTES:
            raise LimitError("blob_too_large", "Blob exceeds the individual transfer limit.", 0)
        credit.reserve(ceiling, allow_oversized=True)
        payload = BytesIO()
        for part in response.iter_bytes():
            deadline.check()
            if len(part) > ceiling - payload.tell():
                raise LimitError("blob_too_large", "Blob exceeds its declared size.", 0)
            payload.write(part)
        if declared is not None and payload.tell() != declared:
            raise FrameError("truncated", "Blob ended early.", 0)
        if not payload.tell():
            raise FrameError("empty_payload", "Transfer record has no payload.", 0)
        return payload.getvalue()

    def write_page(
        self, encoded: EncodedPage, keys: Sequence[Key], limits: Limits, deadline: Deadline
    ) -> tuple[Outcome, ...]:
        try:
            with self.open(
                "POST",
                WRITE_PATH,
                deadline,
                keys=keys,
                accept=JSON_TYPE,
                media=MEDIA_TYPE,
                content=_paced(encoded, deadline),
                size=encoded.size,
                confirming=True,
            ) as response:
                body = _read_bounded(response, limits.max_control_bytes, deadline)
            return parse_outcomes(body, keys, limits)
        except BatchHttpError:
            raise
        except (httpx.ConnectError, httpx.ConnectTimeout, httpx.PoolTimeout) as exc:
            raise _unavailable(exc)
        except Exception as exc:  # noqa: BLE001
            cause = None if isinstance(exc, httpx.LocalProtocolError) else exc
            raise WriteUncertain(
                "Upload was not acknowledged. Check the remote content before sending it again."
            ) from cause


class BatchHttp:
    def __init__(
        self,
        channel: _Channel,
        capabilities: Negotiated,
        metadata: dict[str, Any],
    ) -> None:
        if capabilities.limits is None:
            raise ValueError("Batch transfer needs negotiated limits.")
        self.capabilities = capabilities
        self.limits = capabilities.limits
        self.metadata = metadata
        self._channel = channel
        self._budget = ByteBudget()
        self._held: set[_Held] = set()

    @property
    def closed(self) -> bool:
        return self._channel.control.cancelled

    @property
    def bytes_in_flight(self) -> int:
        return self._budget.used

    def close(self) -> None:
        self._channel.control.cancel()
        while self._held:
            self._held.pop().close()

    def probe(self, keys: Sequence[Key]) -> list[bool]:
        keys = self._checked("probe", keys)
        present: list[bool] = []
        while len(present) < len(keys):
            start = len(present)
            end = _request_end(keys, start, self.limits.max_probe_keys, self.limits)
            window = keys[start:end]
            body = self._channel.exchange_json(
                "POST",
                PROBE_PATH,
                self.limits.max_control_bytes,
                window,
                encode_probe_request(window, self.limits),
            )
            present.extend(parse_probe(body, window, self.limits))
        return present

    def read_pages(self, keys: Sequence[Key]) -> Iterator[Page]:
        return self._read_pages(self._checked("read", keys))

    def _read_pages(self, keys: tuple[Key, ...]) -> Iterator[Page]:
        start = 0
        while start < len(keys):
            end = _request_end(keys, start, self.limits.max_records, self.limits)
            while start < end:
                held, page = self._read_window(keys[start:end])
                start += len(page.records)
                self._held.add(held)
                try:
                    if self.closed:
                        raise TransferCancelled("Transfer was cancelled.")
                    yield page
                finally:
                    del page
                    self._held.discard(held)
                    held.close()

    def _read_window(self, window: tuple[Key, ...]) -> tuple[_Held, Page]:
        try:
            return self._channel.read_page(window, self.limits, self._budget)
        except SingleRequired:
            return self._channel.read_single(window[0], len(window) > 1, self._budget)

    def write_page(self, records: Sequence[Record]) -> tuple[Outcome, ...]:
        self._require("write")
        records = tuple(records)
        try:
            encoded = encode_page(Operation.WRITE, records, limits=self.limits)
        except LimitError as exc:
            if exc.code == "body_too_large" and len(records) == 1:
                raise LimitError(
                    "single_required", "Blob requires an individual transfer.", 0
                ) from None
            raise
        keys = tuple(record.key for record in records)
        size = sum(len(record.payload) for record in records)
        with (
            self._channel.control.exchange() as deadline,
            closing(Reservation(self._budget)) as credit,
        ):
            credit.reserve(size, allow_oversized=len(records) == 1)
            return self._channel.write_page(encoded, keys, self.limits, deadline)

    def _checked(self, capability: str, keys: Sequence[Key]) -> tuple[Key, ...]:
        self._require(capability)
        keys = tuple(keys)
        if keys:
            checked_keys(keys, len(keys))
        return keys

    def _require(self, capability: str) -> None:
        if self.closed:
            raise TransferCancelled("Batch transfer is closed.")
        if not getattr(self.capabilities, capability):
            raise BatchUnavailable(f"Talos server does not support batch {capability}.")


def open_batch(
    backend: HttpRemoteBackend,
    *,
    required: bool = False,
    limits: Limits = PROTOCOL_LIMITS,
    policy: TransferPolicy | None = None,
) -> BatchHttp | None:
    if not callable(getattr(backend.client, "stream", None)):
        if required:
            raise BatchUnavailable("This HTTP client does not support batch transfer.")
        return None
    channel = _Channel(backend, TransferControl(policy or TransferPolicy()))
    body = channel.exchange_json("GET", "", MAX_METADATA_BYTES)
    try:
        metadata = json.loads(body)
    except (ValueError, RecursionError):
        raise ControlError("invalid_json", "Server metadata is not valid JSON.") from None
    capabilities = negotiate(metadata, limits)
    if capabilities.limits is None:
        if required:
            raise BatchUnavailable("Talos server does not support batch transfer.")
        return None
    return BatchHttp(channel, capabilities, metadata)


__all__ = [
    "BatchHttp",
    "BatchHttpError",
    "BatchUnavailable",
    "ImmutableConflict",
    "MissingContent",
    "SingleRequired",
    "TransferCancelled",
    "TransferError",
    "TransferPolicy",
    "TransferTimeout",
    "TransferUnavailable",
    "WriteUncertain",
    "open_batch",
]
