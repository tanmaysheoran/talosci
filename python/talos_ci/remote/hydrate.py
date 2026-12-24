"""Retrieve chunks omitted by a lazy network fetch."""

import json
import os
from contextlib import closing
from pathlib import Path

from talos_ci._native import StorageDurabilityError
from talos_ci.remote.http import RemoteHttpError
from talos_ci.remote.protocol import blob_key
from talos_ci.remote.sync import open_backend
from talos_ci.remote.transfer import layout_chunk_hashes

_STOP_STATUSES = frozenset({401, 403, 500})


class InvalidRemoteChunk(RuntimeError):
    pass


def _install(repo, missing, chunk, raw) -> None:
    try:
        repo.import_raw_blob("chunk", chunk, raw)
    except StorageDurabilityError:
        raise
    except (ValueError, RuntimeError) as exc:
        raise InvalidRemoteChunk(f"Could not accept a retrieved chunk: {exc}") from exc
    missing.remove(chunk)


def _install_page(repo, missing, page) -> None:
    for item in page.records:
        _install(repo, missing, item.key.hex, item.payload)


def _fetch_batch(repo, batch, missing) -> None:
    from talos_ci.remote.batch_http import MissingContent
    from talos_ci.remote.negotiation import Key, TransferError

    try:
        keys = [Key("chunk", chunk) for chunk in sorted(missing)]
        available = [key for key, held in zip(keys, batch.probe(keys), strict=True) if held]
        size = batch.limits.max_records
        for start in range(0, len(available), size):
            window = available[start : start + size]
            while window:
                try:
                    with closing(batch.read_pages(window)) as pages:
                        for page in pages:
                            _install_page(repo, missing, page)
                            del page
                    break
                except MissingContent as exc:
                    if exc.key not in window:
                        raise
                    absent = exc.key
                except FileNotFoundError as exc:
                    absent = next((k for k in window if k.backend_key == str(exc)), None)
                    if absent is None:
                        raise
                window = [key for key in window if key.hex in missing and key != absent]
    except TransferError as exc:
        raise InvalidRemoteChunk(f"Remote returned an invalid transfer: {exc}") from exc


def _fetch_missing(repo, spec, missing) -> None:
    with open_backend(spec, None) as backend:
        if spec["url"].startswith(("http://", "https://")):
            from talos_ci.remote.hosted import select_batch

            try:
                batch = select_batch(backend)
            except ValueError as exc:
                raise InvalidRemoteChunk(f"Invalid transfer configuration: {exc}") from exc
            if batch is not None:
                _fetch_batch(repo, batch, missing)
                return
        for chunk in sorted(missing):
            try:
                raw = backend.get(blob_key("chunk", chunk))
            except FileNotFoundError:
                continue
            _install(repo, missing, chunk, raw)


def _network_remotes(repo, branch) -> list[dict]:
    upstream = repo.branch_upstream(branch) if branch else None
    preferred = upstream["remote"] if upstream else None
    remotes = sorted(repo.remote_list().items(), key=lambda item: item[0] != preferred)
    return [
        spec
        for _, spec in remotes
        if "://" in spec["url"] and not spec["url"].startswith(("file://", "ssh://"))
    ]


def fetch_hydration_chunks(repo, paths) -> None:
    """Retrieve missing remote chunk frames before the core materializes selected paths."""
    status = repo.status()
    selected = set()
    for path in paths or status["lazy_unhydrated"]:
        local = Path(path)
        relative = local.relative_to(repo.root) if local.is_absolute() else local
        selected.add(Path(os.path.normpath(relative)).as_posix())
    if not selected:
        return
    remotes = _network_remotes(repo, status["branch"])
    if not remotes:
        return
    missing = set()
    for entry in repo.snapshot_tree("HEAD")["entries"]:
        if entry["path"] in selected:
            artifact = json.loads(repo.export_raw_blob("object", entry["artifact_id"]))
            layout = json.loads(repo.export_raw_blob("layout", artifact["content_hash"]))
            missing.update(
                chunk
                for chunk in layout_chunk_hashes(layout)
                if not repo.has_raw_blob("chunk", chunk)
            )
    if not missing:
        return
    errors = []
    for spec in remotes:
        try:
            repo.check_remote_allowed(spec["url"])
            _fetch_missing(repo, spec, missing)
        except (StorageDurabilityError, InvalidRemoteChunk):
            raise
        except RemoteHttpError as exc:
            if exc.status_code in _STOP_STATUSES:
                raise
            errors.append(str(exc))
        except (ValueError, RuntimeError, OSError) as exc:
            errors.append(str(exc))
        if not missing:
            return
    if errors:
        raise RuntimeError(f"Could not retrieve lazy chunks: {'; '.join(errors)}")
