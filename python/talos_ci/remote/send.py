from __future__ import annotations

import logging
from collections import Counter, deque
from collections.abc import Iterable, Sequence
from dataclasses import dataclass
from itertools import islice
from typing import TYPE_CHECKING, Any

import httpx

from talos_ci._native import blake3_hex
from talos_ci.remote.batch_http import BatchUnavailable, ImmutableConflict, WriteUncertain
from talos_ci.remote.frames import Record, fit_prefix
from talos_ci.remote.http import RemoteHttpError
from talos_ci.remote.layout_winners import LayoutRaces, inspect_layout, read_layouts
from talos_ci.remote.negotiation import Key, LimitError

if TYPE_CHECKING:
    from talos_ci.remote.batch_http import BatchHttp
    from talos_ci.remote.http import HttpRemoteBackend
    from talos_ci.vcs import TalosRepository

logger = logging.getLogger(__name__)
LENGTH_BATCH = 1024
_UNSENT = (httpx.ConnectError, httpx.ConnectTimeout, httpx.PoolTimeout)


@dataclass(frozen=True, slots=True)
class _Member:
    key: Key
    length: int
    logical_size: int = 0
    digest: str | None = None


class _Sender:
    def __init__(
        self,
        repo: TalosRepository,
        batch: BatchHttp,
        report: dict[str, Any],
        backend: HttpRemoteBackend,
    ) -> None:
        self.repo = repo
        self.batch = batch
        self.report = report
        self.backend = backend
        self.usage: Counter[str] = Counter()
        self.races = LayoutRaces(repo, batch, self.usage)

    def plan_layouts(self, contents: Sequence[str]) -> tuple[list[_Member], list[_Member]]:
        layouts: list[_Member] = []
        needed: dict[str, None] = {}
        skipped: Counter[str] = Counter()
        presence: dict[str, bool] = {}
        window_size = self.batch.limits.max_probe_keys
        for start in range(0, len(contents), window_size):
            window = contents[start : start + window_size]
            local = [self._local_layout(content) for content in window]
            held = self._probe("layout", window)
            sizes = {
                member.key.hex: member.logical_size
                for (member, _), present in zip(local, held, strict=True)
                if present
            }
            remote = read_layouts(self.repo, self.batch, sizes, self.usage)
            selected = [(member, remote.get(member.key.hex, chunks)) for member, chunks in local]
            unknown = list(
                dict.fromkeys(
                    chunk for _, chunks in selected for chunk in chunks if chunk not in presence
                )
            )
            presence.update(zip(unknown, self._probe("chunk", unknown), strict=True))
            for member, chunks in selected:
                if member.key.hex in remote:
                    self._reuse_layout(member, chunks, presence, needed, skipped)
                else:
                    layouts.append(member)
                    needed.update(dict.fromkeys(c for c in chunks if c not in skipped))

        skipped.update(chunk for chunk in needed if presence[chunk])
        self.report["chunks_skipped"] += skipped.total()
        lengths = self._lengths("chunk", list(skipped))
        self.report["bytes_deduplicated"] += sum(
            (length or 0) * count for length, count in zip(lengths, skipped.values(), strict=True)
        )
        missing = [chunk for chunk in needed if not presence[chunk]]
        return self._required("chunk", missing), layouts

    def plan_objects(self, hashes: Sequence[str]) -> list[_Member]:
        presence = self._probe("object", hashes)
        reused = [item for item, present in zip(hashes, presence, strict=True) if present]
        self.report["objects_skipped"] += len(reused)
        self.report["bytes_deduplicated"] += sum(
            length or 0 for length in self._lengths("object", reused)
        )
        missing = [item for item, present in zip(hashes, presence, strict=True) if not present]
        return self._required("object", missing)

    def send(self, kind: str, members: Iterable[_Member]) -> None:
        pending = deque(members)
        maximum = self.batch.limits.max_write_records
        ceiling = maximum
        while pending:
            window = list(islice(pending, ceiling))
            try:
                count = fit_prefix([member.length for member in window], self.batch.limits)
            except LimitError as exc:
                if exc.code != "single_required":
                    raise
                page = window[:1]
                conflict = None
                self._put_individually(page[0])
            else:
                page = window[:count]
                conflict = self._write_page(page)
            for _ in page:
                pending.popleft()
            if conflict is None:
                self.report[f"{kind}s_transferred"] += len(page)
                self.report["bytes_transferred"] += sum(member.length for member in page)
                ceiling = maximum
                continue
            loser = page.pop(conflict)
            self.races.accept_winner(loser.key.hex, loser.logical_size)
            self.report["layouts_skipped"] += 1
            self.report["bytes_deduplicated"] += loser.length
            pending.extendleft(reversed(page))
            ceiling = conflict or maximum

    def _local_layout(self, content: str) -> tuple[_Member, tuple[str, ...]]:
        raw = self.repo.export_raw_blob("layout", content)
        size, chunks = inspect_layout(self.repo, content, raw)
        return _Member(Key("layout", content), len(raw), size, blake3_hex(raw)), chunks

    def _reuse_layout(
        self,
        member: _Member,
        chunks: tuple[str, ...],
        presence: dict[str, bool],
        needed: dict[str, None],
        skipped: Counter[str],
    ) -> None:
        for chunk in chunks:
            if presence[chunk]:
                skipped[chunk] = max(skipped[chunk], 1)
            elif self.repo.has_raw_blob("chunk", chunk):
                needed[chunk] = None
            else:
                raise RuntimeError(
                    f"Required chunk {chunk} for remote layout {member.key.hex} is unavailable "
                    "locally and on the remote."
                )
        self.report["layouts_skipped"] += 1
        self.report["bytes_deduplicated"] += member.length

    def _probe(self, kind: str, hashes: Sequence[str]) -> list[bool]:
        self.usage[f"{kind}_probes"] += len(hashes)
        return self.batch.probe([Key(kind, item) for item in hashes])

    def _lengths(self, kind: str, hashes: list[str]) -> list[int | None]:
        lengths: list[int | None] = []
        for start in range(0, len(hashes), LENGTH_BATCH):
            lengths.extend(self.repo._stored_lengths(kind, hashes[start : start + LENGTH_BATCH]))
        return lengths

    def _required(self, kind: str, hashes: list[str]) -> list[_Member]:
        members = []
        for item, length in zip(hashes, self._lengths(kind, hashes), strict=True):
            if length is None:
                raise RuntimeError(
                    f"Required {kind} {item} is unavailable locally and on the remote."
                )
            members.append(_Member(Key(kind, item), length))
        return members

    def _load(self, member: _Member) -> bytes:
        key = member.key
        payload = self.repo._native._export_verified_blob(key.kind, key.hex, member.length)
        if member.digest is not None and blake3_hex(payload) != member.digest:
            raise RuntimeError(f"Local layout for {key.hex} changed during the push. Run it again.")
        return payload

    def _write_page(self, page: Sequence[_Member]) -> int | None:
        records = [Record(member.key, self._load(member)) for member in page]
        self._count_attempt(page)
        try:
            self.batch.write_page(records)
        except ImmutableConflict as exc:
            if exc.index is None or page[exc.index].key.kind != "layout":
                raise
            return exc.index
        except RemoteHttpError as exc:
            if exc.status_code in (408, 502, 503, 504):
                raise self._uncertain(page) from exc
            raise
        except WriteUncertain as exc:
            raise self._uncertain(page) from exc
        return None

    def _put_individually(self, member: _Member) -> None:
        payload = self._load(member)
        self._count_attempt([member])
        try:
            self.backend.put(member.key.backend_key, payload)
        except RemoteHttpError as exc:
            if exc.status_code in (408, 502, 503, 504):
                raise self._uncertain([member]) from exc
            raise
        except RuntimeError as exc:
            cause = exc.__cause__
            if isinstance(cause, httpx.HTTPError) and not isinstance(cause, _UNSENT):
                raise self._uncertain([member]) from exc
            raise

    def _count_attempt(self, page: Sequence[_Member]) -> None:
        kind = page[0].key.kind
        self.usage[f"{kind}_writes"] += 1
        self.usage["payload_bytes_attempted"] += sum(member.length for member in page)

    def _uncertain(self, page: Sequence[_Member]) -> WriteUncertain:
        try:
            present = sum(self.batch.probe([member.key for member in page]))
        except (RuntimeError, ValueError):
            observed = "The remote content could not be checked."
        else:
            observed = f"The remote now reports {present} of {len(page)} items present."
        return WriteUncertain(
            f"Upload was not acknowledged. {observed} No reference was updated. Run the push again."
        )


def send_inventory(
    repo: TalosRepository,
    batch: BatchHttp,
    inventory: dict[str, Any],
    report: dict[str, Any],
    *,
    backend: HttpRemoteBackend,
) -> None:
    capabilities = batch.capabilities
    if not (capabilities.probe and capabilities.read and capabilities.write):
        raise BatchUnavailable("Batch push needs probe, read and write support on the server.")
    sender = _Sender(repo, batch, report, backend)
    chunks, layouts = sender.plan_layouts(inventory["layouts"])
    objects = sender.plan_objects(inventory["objects"])
    sender.send("chunk", chunks)
    sender.send("layout", layouts)
    sender.send("object", objects)
    if logger.isEnabledFor(logging.DEBUG):
        counts = " ".join(f"{name}={value}" for name, value in sorted(sender.usage.items()))
        logger.debug("batch push %s", counts)


__all__ = ["send_inventory"]
