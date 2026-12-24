from __future__ import annotations

from collections import Counter
from contextlib import closing
from typing import TYPE_CHECKING

from talos_ci.remote.negotiation import Key

if TYPE_CHECKING:
    from talos_ci.remote.batch_http import BatchHttp
    from talos_ci.vcs import TalosRepository

MAX_LAYOUT_RACES = 64


def inspect_layout(
    repo: TalosRepository, content: str, payload: bytes, size: int | None = None
) -> tuple[int, tuple[str, ...]]:
    logical_size, chunks = repo._native._inspect_outgoing_layout(content, payload, size)
    return logical_size, tuple(chunks)


def read_layouts(
    repo: TalosRepository,
    batch: BatchHttp,
    sizes: dict[str, int],
    usage: Counter[str],
    *,
    subject: str = "Remote layout",
) -> dict[str, tuple[str, ...]]:
    found = {}
    with closing(batch.read_pages([Key("layout", content) for content in sizes])) as pages:
        for page in pages:
            for record in page.records:
                content = record.key.hex
                usage["layouts_read"] += 1
                usage["layout_bytes_read"] += len(record.payload)
                try:
                    _, chunks = inspect_layout(repo, content, record.payload, sizes[content])
                except RuntimeError as exc:
                    raise RuntimeError(f"{subject} metadata mismatch for {content}.") from exc
                found[content] = chunks
    return found


class LayoutRaces:
    def __init__(
        self,
        repo: TalosRepository,
        batch: BatchHttp,
        usage: Counter[str],
        budget: int = MAX_LAYOUT_RACES,
    ) -> None:
        self._repo = repo
        self._batch = batch
        self._usage = usage
        self._remaining = budget

    def accept_winner(self, content: str, size: int) -> None:
        if self._remaining < 1:
            raise RuntimeError("Too many remote layouts changed during the push. Run it again.")
        self._remaining -= 1
        self._usage["layout_races"] += 1
        winner = read_layouts(
            self._repo,
            self._batch,
            {content: size},
            self._usage,
            subject="Concurrent remote layout",
        )
        keys = [Key("chunk", chunk) for chunk in winner[content]]
        self._usage["chunk_probes"] += len(keys)
        for key, present in zip(keys, self._batch.probe(keys), strict=True):
            if not present:
                raise RuntimeError(
                    f"Concurrent remote layout for {content} is missing chunk {key.hex}."
                )


__all__ = ["MAX_LAYOUT_RACES", "LayoutRaces", "inspect_layout", "read_layouts"]
