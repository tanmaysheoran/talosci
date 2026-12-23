"""Retrieve chunks omitted by a lazy network fetch."""

import json
from pathlib import Path

from talos_ci._native import StorageDurabilityError
from talos_ci.remote.protocol import blob_key
from talos_ci.remote.sync import open_backend
from talos_ci.remote.transfer import layout_chunk_hashes


def fetch_hydration_chunks(repo, paths) -> None:
    """Retrieve missing remote chunk frames before the core materializes selected paths."""
    status = repo.status()
    selected = {
        Path(path).resolve().relative_to(repo.root.resolve()).as_posix()
        if Path(path).is_absolute()
        else Path(path).as_posix()
        for path in paths or status["lazy_unhydrated"]
    }
    if not selected:
        return
    remotes = [
        spec
        for spec in repo.remote_list().values()
        if "://" in spec["url"] and not spec["url"].startswith(("file://", "ssh://"))
    ]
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
            with open_backend(spec, None) as backend:
                for chunk in sorted(missing):
                    try:
                        raw = backend.get(blob_key("chunk", chunk))
                    except FileNotFoundError:
                        continue
                    repo.import_raw_blob("chunk", chunk, raw)
                    missing.remove(chunk)
        except StorageDurabilityError:
            raise
        except (ValueError, RuntimeError, OSError) as exc:
            errors.append(str(exc))
        if not missing:
            return
    if errors:
        raise RuntimeError(f"Could not retrieve lazy chunks: {'; '.join(errors)}")
