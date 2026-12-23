from __future__ import annotations

from collections.abc import Callable, Iterator, Sequence
from dataclasses import dataclass, field
from enum import IntEnum
from io import BytesIO
from struct import Struct
from typing import Protocol, Self

from talos_ci.remote.negotiation import (
    PROTOCOL_LIMITS,
    ByteBudget,
    FrameError,
    Key,
    LimitError,
    Limits,
    checked_keys,
)

MEDIA_TYPE = "application/vnd.talos.cas-batch.v1"
MAGIC = b"TCB1"
MORE = 1
PAGE_HEADER = Struct(">4sBBHQ")
MEMBER_HEADER = Struct(">B32sQ")
MIN_MEMBER_BYTES = MEMBER_HEADER.size + 1
TARGET_PAGE_BYTES = 16 * 1024 * 1024
_COALESCE_BYTES = 64 * 1024
_CODES = {"object": 1, "layout": 2, "chunk": 3}
_KINDS = {code: kind for kind, code in _CODES.items()}


class Operation(IntEnum):
    READ = 1
    WRITE = 2


@dataclass(frozen=True, slots=True)
class Record:
    key: Key
    payload: bytes = field(repr=False)


@dataclass(frozen=True, slots=True)
class Page:
    operation: Operation
    records: tuple[Record, ...]
    more: bool


def page_bytes(lengths: Sequence[int]) -> int:
    return PAGE_HEADER.size + MEMBER_HEADER.size * len(lengths) + sum(lengths)


def fit_prefix(
    lengths: Sequence[int], limits: Limits = PROTOCOL_LIMITS, target: int = TARGET_PAGE_BYTES
) -> int:
    if not lengths:
        raise FrameError("empty_page", "Transfer page has no records.")
    if type(target) is not int or target < 1:
        raise ValueError("Transfer page target must be a positive integer.")
    ceiling = min(target, limits.max_body_bytes)
    total = PAGE_HEADER.size
    count = min(len(lengths), limits.max_records)
    for index in range(count):
        length = lengths[index]
        _check_length(length, index)
        total += MEMBER_HEADER.size + length
        if index == 0 and total > limits.max_body_bytes:
            raise LimitError("single_required", "Blob requires an individual transfer.", 0)
        if index > 0 and total > ceiling:
            return index
    return count


def _check_length(length: int, index: int) -> None:
    if type(length) is not int:
        raise TypeError("Transfer members need a whole length.")
    if length < 1:
        raise FrameError("empty_payload", "Transfer record has no payload.", index)


class EncodedPage:
    def __init__(
        self,
        header: bytes,
        size: int,
        members: tuple[tuple[Key, int], ...],
        load: Callable[[int, Key], bytes],
    ) -> None:
        self._header = header
        self._members = members
        self._load = load
        self.size = size

    def __iter__(self) -> Iterator[bytes]:
        pending = bytearray(self._header)
        for index, (key, length) in enumerate(self._members):
            payload = self._load(index, key)
            if type(payload) is not bytes or len(payload) != length:
                raise FrameError("length_changed", "Blob changed while encoding.", index)
            pending += MEMBER_HEADER.pack(_CODES[key.kind], bytes.fromhex(key.hex), length)
            if length < _COALESCE_BYTES:
                pending += payload
            if length >= _COALESCE_BYTES or len(pending) >= _COALESCE_BYTES:
                yield bytes(pending)
                pending.clear()
            if length >= _COALESCE_BYTES:
                yield payload
            del payload
        if pending:
            yield bytes(pending)


def _page_ceiling(operation: Operation, limits: Limits) -> int:
    return limits.max_records if operation is Operation.READ else limits.max_write_records


def stream_page(
    operation: Operation,
    members: Sequence[tuple[Key, int]],
    load: Callable[[Key], bytes],
    more: bool = False,
    limits: Limits = PROTOCOL_LIMITS,
) -> EncodedPage:
    return _encode(operation, members, lambda _, key: load(key), more, limits)


def encode_page(
    operation: Operation,
    records: Sequence[Record],
    more: bool = False,
    limits: Limits = PROTOCOL_LIMITS,
) -> EncodedPage:
    if len(records) > _page_ceiling(operation, limits):
        raise LimitError("too_many_records", "Transfer page has too many records.")
    records = tuple(records)
    members = []
    for record in records:
        if not isinstance(record, Record) or type(record.payload) is not bytes:
            raise TypeError("Transfer records need a Record with a bytes payload.")
        members.append((record.key, len(record.payload)))
    return _encode(operation, members, lambda index, _: records[index].payload, more, limits)


def _encode(
    operation: Operation,
    members: Sequence[tuple[Key, int]],
    load: Callable[[int, Key], bytes],
    more: bool,
    limits: Limits,
) -> EncodedPage:
    if not isinstance(operation, Operation) or type(more) is not bool:
        raise TypeError("Transfer page needs an Operation and a Boolean continuation.")
    if more and operation is Operation.WRITE:
        raise FrameError("invalid_flags", "Write pages cannot continue.")
    if not members:
        raise FrameError("empty_page", "Transfer page has no records.")
    if len(members) > _page_ceiling(operation, limits):
        raise LimitError("too_many_records", "Transfer page has too many records.")
    total = PAGE_HEADER.size
    seen = set()
    frozen = []
    for index, (key, length) in enumerate(members):
        if not isinstance(key, Key):
            raise TypeError("Transfer members need a Key.")
        _check_length(length, index)
        if key in seen:
            raise FrameError("duplicate_key", "Transfer page repeats a key.", index)
        if operation is Operation.WRITE and index and key.kind != frozen[0][0].kind:
            raise FrameError("mixed_kinds", "Write page mixes blob kinds.", index)
        seen.add(key)
        frozen.append((key, length))
        total += MEMBER_HEADER.size + length
        if total > limits.max_body_bytes:
            raise LimitError("body_too_large", "Transfer page is too large.")
    header = PAGE_HEADER.pack(
        MAGIC, operation, MORE if more else 0, len(members), total - PAGE_HEADER.size
    )
    return EncodedPage(header, total, tuple(frozen), load)


class Credits(Protocol):
    def reserve(self, size: int, *, allow_oversized: bool = False) -> None: ...

    def release(self, size: int) -> None: ...


class PageReader:
    """Decode one finite page. Call finish at transport EOF and consume the page before closing."""

    def __init__(
        self,
        operation: Operation,
        limits: Limits = PROTOCOL_LIMITS,
        *,
        expected: Sequence[Key] | None = None,
        budget: Credits | None = None,
    ) -> None:
        if not isinstance(operation, Operation):
            raise TypeError("Transfer page needs an Operation.")
        if (operation is Operation.READ) != (expected is not None):
            raise TypeError("Only read pages take the requested keys.")
        if expected is not None:
            checked_keys(expected, limits.max_records)
        self._operation = operation
        self._limits = limits
        self._expected = None if expected is None else tuple(expected)
        self._budget = ByteBudget() if budget is None else budget
        self._reserved = 0
        self._state = "header"
        self._prefix = bytearray()
        self._records: list[Record] = []
        self._seen: set[Key] = set()
        self._count = 0
        self._remaining = 0
        self._more = False
        self._key: Key | None = None
        self._payload: BytesIO | None = None
        self._missing = 0

    def __enter__(self) -> Self:
        return self

    def __exit__(self, *_exc: object) -> None:
        self.close()

    def close(self) -> None:
        self._state = "closed"
        self._records.clear()
        self._seen.clear()
        self._prefix.clear()
        self._payload = None
        reserved, self._reserved = self._reserved, 0
        if reserved:
            self._budget.release(reserved)

    def feed(self, data: bytes | bytearray | memoryview) -> None:
        self._require_open()
        try:
            if data:
                self._consume(memoryview(data).cast("B"))
        except BaseException:
            self.close()
            raise

    def finish(self) -> Page:
        self._require_open()
        if self._state != "complete":
            index = len(self._records) if self._state != "header" else None
            self.close()
            raise FrameError("truncated", "Transfer page ended early.", index)
        page = Page(self._operation, tuple(self._records), self._more)
        self._records.clear()
        self._state = "finished"
        return page

    def _require_open(self) -> None:
        if self._state in ("closed", "finished"):
            raise FrameError("closed", "Transfer page reader is closed.")

    def _consume(self, view: memoryview) -> None:
        offset = 0
        while offset < len(view):
            if self._state == "complete":
                raise FrameError("trailing_data", "Transfer page has trailing data.")
            if self._state == "payload":
                assert self._payload is not None
                part = view[offset : offset + self._missing]
                self._payload.write(part)
                self._missing -= len(part)
                if not self._missing:
                    self._close_member()
            else:
                struct = PAGE_HEADER if self._state == "header" else MEMBER_HEADER
                part = view[offset : offset + struct.size - len(self._prefix)]
                self._prefix += part
                if len(self._prefix) == struct.size:
                    values = struct.unpack(self._prefix)
                    self._prefix.clear()
                    if self._state == "header":
                        self._open_page(*values)
                    else:
                        self._open_member(*values)
            offset += len(part)

    def _open_page(
        self, magic: bytes, operation: int, flags: int, count: int, remaining: int
    ) -> None:
        if magic != MAGIC:
            raise FrameError("unsupported_version", "Transfer page format is unsupported.")
        if operation != self._operation:
            raise FrameError("invalid_operation", "Transfer page has the wrong operation.")
        if flags & ~(MORE if self._operation is Operation.READ else 0):
            raise FrameError("invalid_flags", "Transfer page has unknown flags.")
        if not count:
            raise FrameError("empty_page", "Transfer page has no records.")
        if count > _page_ceiling(self._operation, self._limits):
            raise LimitError("too_many_records", "Transfer page has too many records.")
        if remaining > self._limits.max_body_bytes - PAGE_HEADER.size:
            raise LimitError("body_too_large", "Transfer page is too large.")
        if remaining < count * MIN_MEMBER_BYTES:
            raise FrameError("length_mismatch", "Transfer page length is inconsistent.")
        self._more = bool(flags & MORE)
        if self._expected is not None:
            if count > len(self._expected):
                raise FrameError("count_mismatch", "Transfer page exceeds the request.")
            if self._more != (count < len(self._expected)):
                raise FrameError("more_mismatch", "Transfer page continuation is inconsistent.")
        self._count = count
        self._remaining = remaining
        self._state = "member"

    def _open_member(self, code: int, digest: bytes, length: int) -> None:
        index = len(self._records)
        if code not in _KINDS:
            raise FrameError("invalid_kind", "Transfer record has an unknown kind.", index)
        key = Key(_KINDS[code], digest.hex())
        if key in self._seen:
            raise FrameError("duplicate_key", "Transfer page repeats a key.", index)
        if self._expected is not None and key != self._expected[index]:
            raise FrameError("unexpected_key", "Transfer record does not match the request.", index)
        if self._operation is Operation.WRITE and index and key.kind != self._records[0].key.kind:
            raise FrameError("mixed_kinds", "Write page mixes blob kinds.", index)
        if not length:
            raise FrameError("empty_payload", "Transfer record has no payload.", index)
        later = self._count - index - 1
        available = self._remaining - MEMBER_HEADER.size - later * MIN_MEMBER_BYTES
        if length > available or (not later and length != available):
            raise FrameError("length_mismatch", "Transfer record length is inconsistent.", index)
        if index == 0:
            size = self._remaining - self._count * MEMBER_HEADER.size
            self._budget.reserve(size, allow_oversized=self._count == 1)
            self._reserved = size
        self._seen.add(key)
        self._remaining -= MEMBER_HEADER.size + length
        self._key = key
        self._payload = BytesIO()
        self._missing = length
        self._state = "payload"

    def _close_member(self) -> None:
        assert self._key is not None and self._payload is not None
        self._records.append(Record(self._key, self._payload.getvalue()))
        self._payload = None
        self._state = "member" if len(self._records) < self._count else "complete"
