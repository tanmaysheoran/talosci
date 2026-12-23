from __future__ import annotations

import json
from collections.abc import Mapping, Sequence
from dataclasses import asdict, dataclass, fields
from enum import StrEnum
from threading import Lock
from typing import Any

from talos_ci.remote.protocol import blob_key, checked_hash

PROBE = "batch-probe-v1"
READ = "batch-read-v1"
WRITE = "batch-write-v1"
SUBSET = "subset-v1"
LIMITS_FIELD = "batch_v1"
VERSION = 1
KINDS = ("object", "layout", "chunk")

MIN_BODY_BYTES = 58
MIN_CONTROL_BYTES = 100
MAX_IN_FLIGHT_BYTES = 32 * 1024 * 1024


class TransferError(ValueError):
    def __init__(self, code: str, message: str, index: int | None = None) -> None:
        self.code = code
        self.index = index
        super().__init__(message)


class ControlError(TransferError):
    pass


class FrameError(TransferError):
    pass


class LimitError(TransferError):
    pass


class CapacityError(TransferError):
    pass


class NegotiationError(TransferError):
    pass


class ByteBudget:
    def __init__(self, capacity: int = MAX_IN_FLIGHT_BYTES) -> None:
        if type(capacity) is not int or capacity < 1:
            raise ValueError("Transfer memory budget must be a positive integer.")
        self._capacity = capacity
        self._used = 0
        self._lock = Lock()

    @property
    def used(self) -> int:
        with self._lock:
            return self._used

    def reserve(self, size: int, *, allow_oversized: bool = False) -> None:
        if type(size) is not int or not 1 <= size <= PROTOCOL_LIMITS.max_body_bytes:
            raise ValueError("Transfer memory reservation is outside the page limit.")
        with self._lock:
            if self._used + size > self._capacity and (self._used or not allow_oversized):
                raise CapacityError("capacity", "Transfer memory budget is exhausted.")
            self._used += size

    def release(self, size: int) -> None:
        with self._lock:
            if type(size) is not int or not 1 <= size <= self._used:
                raise ValueError("Transfer memory release exceeds the reservation.")
            self._used -= size


@dataclass(frozen=True, slots=True)
class Limits:
    max_probe_keys: int = 2048
    max_records: int = 512
    max_body_bytes: int = 64 * 1024 * 1024
    max_control_bytes: int = 256 * 1024
    max_parallel: int = 2

    def __post_init__(self) -> None:
        for field in fields(self):
            value = getattr(self, field.name)
            if type(value) is not int or not 1 <= value <= field.default:
                raise NegotiationError("invalid_limits", f"Invalid transfer limit {field.name}.")
        if self.max_body_bytes < MIN_BODY_BYTES or self.max_control_bytes < MIN_CONTROL_BYTES:
            raise NegotiationError(
                "invalid_limits", "Transfer limits cannot carry one key and one record."
            )

    @property
    def max_write_records(self) -> int:
        empty_response = len(b'{"version":1,"outcomes":[]}')
        longest_item = len(b'"identical",')
        return min(self.max_records, (self.max_control_bytes - empty_response + 1) // longest_item)

    def intersect(self, other: Limits) -> Limits:
        return Limits(
            **{
                field.name: min(getattr(self, field.name), getattr(other, field.name))
                for field in fields(self)
            }
        )

    def advertisement(self) -> dict[str, int]:
        return asdict(self)


PROTOCOL_LIMITS = Limits()


@dataclass(frozen=True, slots=True)
class Negotiated:
    probe: bool = False
    read: bool = False
    write: bool = False
    subset: bool = False
    limits: Limits | None = None


def parse_limits(value: Any) -> Limits:
    names = {field.name for field in fields(Limits)}
    if not isinstance(value, Mapping) or set(value) != names:
        raise NegotiationError("invalid_limits", "Server advertised malformed transfer limits.")
    for name in names:
        if type(value[name]) is not int:
            raise NegotiationError("invalid_limits", f"Invalid transfer limit {name}.")
    return Limits(**{name: min(value[name], getattr(PROTOCOL_LIMITS, name)) for name in names})


def negotiate(metadata: Any, own: Limits = PROTOCOL_LIMITS) -> Negotiated:
    advertised = metadata.get("capabilities", []) if isinstance(metadata, Mapping) else None
    if not isinstance(advertised, list) or any(type(name) is not str for name in advertised):
        raise NegotiationError("invalid_capabilities", "Server advertised malformed capabilities.")
    probe, read, write, subset = (name in advertised for name in (PROBE, READ, WRITE, SUBSET))
    limits = parse_limits(metadata[LIMITS_FIELD]) if LIMITS_FIELD in metadata else None
    if not (probe or read or write or subset):
        return Negotiated()
    if subset and not (probe and read):
        raise NegotiationError(
            "invalid_capabilities", "Server advertised subsets without batch probe and read."
        )
    if limits is None:
        raise NegotiationError("invalid_limits", "Server omitted its transfer limits.")
    return Negotiated(probe, read, write, subset, own.intersect(limits))


class ControlBody:
    def __init__(self, limits: Limits = PROTOCOL_LIMITS) -> None:
        self._ceiling = limits.max_control_bytes
        self._data: bytearray | None = bytearray()

    def feed(self, data: bytes) -> None:
        pending = self._pending()
        if len(data) > self._ceiling - len(pending):
            self._data = None
            raise LimitError("control_too_large", "Transfer control body is too large.")
        pending.extend(data)

    def finish(self) -> bytes:
        pending = self._pending()
        self._data = None
        return bytes(pending)

    def _pending(self) -> bytearray:
        if self._data is None:
            raise ControlError("closed", "Transfer control body reader is closed.")
        return self._data


def _unique_object(pairs: list[tuple[str, Any]]) -> dict[str, Any]:
    result = dict(pairs)
    if len(result) != len(pairs):
        raise ControlError("duplicate_name", "Transfer control body repeats a field.")
    return result


def _reject_number(_value: str) -> None:
    raise ControlError("invalid_json", "Transfer control numbers must be whole.")


def _parse_control(body: bytes, field: str, limits: Limits) -> list[Any]:
    if len(body) > limits.max_control_bytes:
        raise LimitError("control_too_large", "Transfer control body is too large.")
    try:
        value = json.loads(
            body.decode("utf-8"),
            object_pairs_hook=_unique_object,
            parse_float=_reject_number,
            parse_constant=_reject_number,
        )
    except ControlError:
        raise
    except (ValueError, RecursionError):
        raise ControlError("invalid_json", "Transfer control body is not valid JSON.") from None
    if type(value) is not dict or "version" not in value:
        raise ControlError("invalid_fields", "Transfer control body has unexpected fields.")
    if type(value["version"]) is not int or value["version"] != VERSION:
        raise ControlError("unsupported_version", "Transfer control version is unsupported.")
    if set(value) != {"version", field}:
        raise ControlError("invalid_fields", "Transfer control body has unexpected fields.")
    if type(value[field]) is not list:
        raise ControlError("invalid_fields", f"Transfer control field {field} must be a list.")
    return value[field]


def _encode_control(field: str, values: list[Any], limits: Limits) -> bytes:
    body = json.dumps({"version": VERSION, field: values}, separators=(",", ":")).encode("ascii")
    if len(body) > limits.max_control_bytes:
        raise LimitError("control_too_large", "Transfer control body is too large.")
    return body


class Outcome(StrEnum):
    STORED = "stored"
    IDENTICAL = "identical"


@dataclass(frozen=True, slots=True)
class Key:
    kind: str
    hex: str

    def __post_init__(self) -> None:
        if type(self.kind) is not str or self.kind not in KINDS:
            raise ControlError("invalid_key", "Transfer key has an unknown kind.")
        if type(self.hex) is str and len(self.hex) == 64:
            try:
                checked_hash(self.hex)
            except ValueError:
                pass
            else:
                return
        raise ControlError("invalid_key", "Transfer key has an invalid hash.")

    @property
    def backend_key(self) -> str:
        return blob_key(self.kind, self.hex)

    @classmethod
    def from_backend_key(cls, value: str) -> Key:
        parts = value.split("/", 3) if type(value) is str and 74 <= len(value) <= 75 else []
        if len(parts) == 3 and parts[0].endswith("s"):
            key = cls(parts[0][:-1], parts[2])
            if key.backend_key == value:
                return key
        raise ControlError("invalid_key", "Transfer key has a malformed backend path.")


def _checked_count(count: int, maximum: int) -> None:
    if not count:
        raise ControlError("empty_items", "Transfer control list is empty.")
    if count > maximum:
        raise LimitError("too_many_items", "Transfer control list has too many items.")


def checked_keys(keys: Sequence[Key], maximum: int) -> None:
    _checked_count(len(keys), maximum)
    seen = set()
    for index, key in enumerate(keys):
        if not isinstance(key, Key):
            raise TypeError("Transfer keys must be Key values.")
        if key in seen:
            raise ControlError("duplicate_key", "Transfer request repeats a key.", index)
        seen.add(key)


def _encode_keys(keys: Sequence[Key], maximum: int, limits: Limits) -> bytes:
    checked_keys(keys, maximum)
    return _encode_control("keys", [[key.kind, key.hex] for key in keys], limits)


def _parse_keys(body: bytes, maximum: int, limits: Limits) -> tuple[Key, ...]:
    rows = _parse_control(body, "keys", limits)
    _checked_count(len(rows), maximum)
    keys = []
    for index, row in enumerate(rows):
        if type(row) is not list or len(row) != 2:
            raise ControlError("invalid_key", "Transfer key must be a kind and hash pair.", index)
        try:
            keys.append(Key(*row))
        except ControlError as exc:
            raise ControlError(exc.code, str(exc), index) from None
    checked_keys(keys, maximum)
    return tuple(keys)


def encode_probe_request(keys: Sequence[Key], limits: Limits = PROTOCOL_LIMITS) -> bytes:
    return _encode_keys(keys, limits.max_probe_keys, limits)


def parse_probe_request(body: bytes, limits: Limits = PROTOCOL_LIMITS) -> tuple[Key, ...]:
    return _parse_keys(body, limits.max_probe_keys, limits)


def encode_read_request(keys: Sequence[Key], limits: Limits = PROTOCOL_LIMITS) -> bytes:
    return _encode_keys(keys, limits.max_records, limits)


def parse_read_request(body: bytes, limits: Limits = PROTOCOL_LIMITS) -> tuple[Key, ...]:
    return _parse_keys(body, limits.max_records, limits)


def encode_probe(present: Sequence[bool], limits: Limits = PROTOCOL_LIMITS) -> bytes:
    _checked_count(len(present), limits.max_probe_keys)
    if any(type(value) is not bool for value in present):
        raise TypeError("Probe answers must be Boolean.")
    return _encode_control("present", list(present), limits)


def parse_probe(
    body: bytes, keys: Sequence[Key], limits: Limits = PROTOCOL_LIMITS
) -> tuple[bool, ...]:
    values = _parse_control(body, "present", limits)
    checked_keys(keys, limits.max_probe_keys)
    _checked_count(len(values), limits.max_probe_keys)
    if len(values) != len(keys):
        raise ControlError("count_mismatch", "Probe answers do not match the request.")
    for index, value in enumerate(values):
        if type(value) is not bool:
            raise ControlError("invalid_answer", "Probe answer is not Boolean.", index)
    return tuple(values)


def encode_outcomes(outcomes: Sequence[Outcome], limits: Limits = PROTOCOL_LIMITS) -> bytes:
    _checked_count(len(outcomes), limits.max_write_records)
    return _encode_control("outcomes", [Outcome(value).value for value in outcomes], limits)


def parse_outcomes(
    body: bytes, keys: Sequence[Key], limits: Limits = PROTOCOL_LIMITS
) -> tuple[Outcome, ...]:
    values = _parse_control(body, "outcomes", limits)
    checked_keys(keys, limits.max_write_records)
    _checked_count(len(values), limits.max_write_records)
    if len(values) != len(keys):
        raise ControlError("count_mismatch", "Write outcomes do not match the request.")
    outcomes = []
    for index, value in enumerate(values):
        if type(value) is not str or value not in ("stored", "identical"):
            raise ControlError("invalid_outcome", "Write outcome is unknown.", index)
        outcomes.append(Outcome(value))
    return tuple(outcomes)
