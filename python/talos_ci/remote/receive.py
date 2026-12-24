from __future__ import annotations

import json
from collections.abc import Sequence
from contextlib import closing
from typing import TYPE_CHECKING, Any

from talos_ci.remote.negotiation import Key
from talos_ci.remote.transfer import transfer_pin

if TYPE_CHECKING:
    from talos_ci.remote.batch_http import BatchHttp
    from talos_ci.vcs import TalosRepository


def _receive_pages(native, handle, batch: BatchHttp, keys: Sequence[Key]) -> None:
    received = 0
    with closing(batch.read_pages(keys)) as pages:
        for page in pages:
            native._accept_page(
                handle,
                [(item.key.kind, item.key.hex, item.payload) for item in page.records],
            )
            received += len(page.records)
            del page
    if received != len(keys):
        raise RuntimeError("Transfer ended before all requested content arrived.")


def receive_branch(
    repo: TalosRepository,
    batch: BatchHttp,
    spec: dict[str, Any],
    *,
    expected_url: str | None = None,
) -> dict[str, Any]:
    native = repo._native
    with transfer_pin(repo, spec["target"]):
        handle = native._start_acquisition(json.dumps(spec))
        try:
            if expected_url is not None:
                current = repo.remote_list().get(spec["remote"], {}).get("url")
                if current != expected_url:
                    raise RuntimeError("Configured remote changed during discovery.")
            while True:
                operation, rows = native._next_requests(handle)
                if operation == "ready":
                    return json.loads(native._finish_acquisition(handle))
                keys = [Key(*row) for row in rows]
                if operation == "probe":
                    native._accept_probe(handle, batch.probe(keys))
                elif operation == "read":
                    _receive_pages(native, handle, batch, keys)
                else:
                    raise RuntimeError(f"Unsupported transfer request '{operation}'.")
        finally:
            native._cancel_acquisition(handle)
