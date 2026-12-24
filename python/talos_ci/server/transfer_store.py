from __future__ import annotations

import logging
from collections.abc import Iterator, Sequence
from contextlib import contextmanager
from dataclasses import dataclass
from uuid import uuid4

from fastapi import HTTPException

from talos_ci._native import StorageDurabilityError
from talos_ci.remote.frames import (
    TARGET_PAGE_BYTES,
    EncodedPage,
    Operation,
    Record,
    encode_page,
    fit_prefix,
    page_bytes,
)
from talos_ci.remote.negotiation import PROTOCOL_LIMITS, Key, Outcome, TransferError
from talos_ci.server.transfer_limits import rejection
from talos_ci.server.workspaces import repo_lock
from talos_ci.vcs import TalosRepository

logger = logging.getLogger(__name__)
LENGTH_BATCH = 1024


class PageChanged(Exception):
    pass


@dataclass(frozen=True, slots=True)
class ReadPlan:
    members: tuple[tuple[Key, int], ...]
    more: bool

    @property
    def size(self) -> int:
        return page_bytes([length for _, length in self.members])


@contextmanager
def storage_errors(operation: str) -> Iterator[None]:
    try:
        yield
    except (StorageDurabilityError, HTTPException, TransferError):
        raise
    except (RuntimeError, OSError, ValueError) as exc:
        reference = uuid4().hex
        logger.error("transfer storage failure %s during %s", reference, operation, exc_info=exc)
        raise rejection(
            500,
            "storage_failed",
            message=f"Talos could not read or verify stored data. Reference: {reference}",
        ) from exc


def measure(repository: TalosRepository, kind: str, hashes: list[str]) -> list[int | None]:
    lookup = repository._stored_lengths
    if lookup is None:
        raise RuntimeError("Stored length lookup is unavailable.")
    return lookup(kind, hashes)


def export_verified(repository: TalosRepository, key: Key, length: int) -> bytes:
    return repository._native._export_verified_blob(key.kind, key.hex, length)


def stored_lengths(repository: TalosRepository, keys: Sequence[Key]) -> list[int | None]:
    positions: dict[str, list[int]] = {}
    for position, key in enumerate(keys):
        positions.setdefault(key.kind, []).append(position)
    lengths: list[int | None] = [None] * len(keys)
    for kind, members in positions.items():
        for start in range(0, len(members), LENGTH_BATCH):
            batch = members[start : start + LENGTH_BATCH]
            measured = measure(repository, kind, [keys[position].hex for position in batch])
            for position, length in zip(batch, measured, strict=True):
                lengths[position] = length
    return lengths


def probe_keys(repository: TalosRepository, keys: Sequence[Key]) -> list[bool]:
    with storage_errors("batch probe"):
        return [length is not None for length in stored_lengths(repository, keys)]


def plan_page(
    repository: TalosRepository, keys: Sequence[Key], target: int = TARGET_PAGE_BYTES
) -> ReadPlan:
    with storage_errors("batch read planning"):
        known: list[int] = []
        for length in stored_lengths(repository, keys):
            if length is None:
                break
            if length < 1:
                raise RuntimeError(f"Stored blob {keys[len(known)].backend_key} is empty.")
            known.append(length)
        if not known:
            raise rejection(404, "missing", 0)
        count = fit_prefix(known, PROTOCOL_LIMITS, target)
        if count == len(known) < len(keys):
            raise rejection(404, "missing", count)
        members = tuple(zip(keys[:count], known[:count], strict=True))
        return ReadPlan(members, count < len(keys))


def load_page(repository: TalosRepository, plan: ReadPlan) -> EncodedPage:
    with storage_errors("batch read"):
        records = [
            Record(key, _load(repository, index, key, length))
            for index, (key, length) in enumerate(plan.members)
        ]
        return encode_page(Operation.READ, records, plan.more)


def _load(repository: TalosRepository, index: int, key: Key, length: int) -> bytes:
    try:
        return _export(repository, key, length)
    except StorageDurabilityError:
        raise
    except (RuntimeError, OSError, ValueError) as exc:
        current = stored_lengths(repository, (key,))[0]
        if current is None:
            raise rejection(404, "missing", index) from exc
        if current != length:
            raise PageChanged from exc
    return _export(repository, key, length)


def _export(repository: TalosRepository, key: Key, length: int) -> bytes:
    payload = export_verified(repository, key, length)
    if type(payload) is not bytes or len(payload) != length:
        raise RuntimeError(f"Stored blob {key.backend_key} does not have its measured length.")
    return payload


GROUP_FILES = 64
GROUP_BYTES = 16 * 1024 * 1024


def store_page(
    repository: TalosRepository, records: Sequence[Record], *, grouped: bool = False
) -> list[Outcome]:
    if not grouped or any(record.key.kind != "chunk" for record in records):
        return [_store(repository, index, record) for index, record in enumerate(records)]

    outcomes = []
    start = 0
    while start < len(records):
        group = []
        size = 0
        for record in records[start : start + GROUP_FILES]:
            size += len(record.payload)
            if size > GROUP_BYTES:
                break
            group.append((record.key.hex, record.payload))
        if not group:
            outcomes.append(_store(repository, start, records[start]))
            start += 1
            continue
        with repo_lock(repository), storage_errors("batch chunk installation"):
            installed, bad, conflict = repository._native._install_chunk_page(group)
            if bad is not None:
                if conflict:
                    raise rejection(409, "immutable_conflict", start + bad)
                raise rejection(422, "invalid_blob", start + bad)
            if len(installed) != len(group):
                raise RuntimeError("Incomplete chunk installation result.")
            outcomes.extend(Outcome.STORED if new else Outcome.IDENTICAL for new in installed)
        start += len(group)
    return outcomes


def _store(repository: TalosRepository, index: int, record: Record) -> Outcome:
    kind, hash_id = record.key.kind, record.key.hex
    with repo_lock(repository), storage_errors("batch write"):
        if repository.has_raw_blob(kind, hash_id):
            _require_identical(repository, index, record)
            repository._confirm_raw_blobs(kind, [hash_id])
            return Outcome.IDENTICAL
        try:
            repository.import_raw_blob(kind, hash_id, record.payload)
        except StorageDurabilityError:
            raise
        except (RuntimeError, ValueError) as exc:
            raise rejection(422, "invalid_blob", index) from exc
        if kind != "object":
            _require_identical(repository, index, record)
        return Outcome.STORED


def _require_identical(repository: TalosRepository, index: int, record: Record) -> None:
    if repository.export_raw_blob(record.key.kind, record.key.hex) != record.payload:
        raise rejection(409, "immutable_conflict", index)
