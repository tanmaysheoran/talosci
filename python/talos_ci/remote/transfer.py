"""Transfer verified content-addressed snapshots and their dependencies."""

import json
from contextlib import contextmanager
from uuid import uuid4

from talos_ci.remote.http import RemoteHttpError
from talos_ci.remote.protocol import blob_key, checked_hash


def transfer_report(direction, remote, branch, snapshot_id) -> dict:
    return {
        "direction": direction,
        "remote": remote,
        "branch": branch,
        "snapshot_id": snapshot_id,
        "objects_transferred": 0,
        "objects_skipped": 0,
        "layouts_transferred": 0,
        "layouts_skipped": 0,
        "chunks_transferred": 0,
        "chunks_skipped": 0,
        "lazy_chunks_deferred": 0,
        "bytes_transferred": 0,
        "bytes_deduplicated": 0,
    }


def upload_inventory(repo, backend, inventory, report):
    chunks_needed = []
    seen_chunks = set()
    skipped_chunks = set()
    layouts_to_upload = []

    for content_hash in inventory["layouts"]:
        local_raw = repo.export_raw_blob("layout", content_hash)
        local_layout = json.loads(local_raw)
        key = blob_key("layout", content_hash)
        if backend.exists(key):
            remote_layout = json.loads(backend.get(key))
            if (
                remote_layout.get("content_hash") != content_hash
                or remote_layout.get("size_bytes") != local_layout.get("size_bytes")
            ):
                raise RuntimeError(f"Remote layout metadata mismatch for {content_hash}.")
            for chunk in layout_chunk_hashes(remote_layout):
                if backend.exists(blob_key("chunk", chunk)):
                    if chunk not in skipped_chunks:
                        skipped_chunks.add(chunk)
                        report["chunks_skipped"] += 1
                        if repo.has_raw_blob("chunk", chunk):
                            report["bytes_deduplicated"] += len(repo.export_raw_blob("chunk", chunk))
                elif repo.has_raw_blob("chunk", chunk):
                    if chunk not in seen_chunks:
                        seen_chunks.add(chunk)
                        chunks_needed.append(chunk)
                else:
                    raise RuntimeError(
                        f"Required chunk {chunk} for remote layout {content_hash} is unavailable locally and on the remote."
                    )
            report["layouts_skipped"] += 1
            report["bytes_deduplicated"] += len(local_raw)
        else:
            for chunk in layout_chunk_hashes(local_layout):
                if chunk not in seen_chunks and chunk not in skipped_chunks:
                    seen_chunks.add(chunk)
                    chunks_needed.append(chunk)
            layouts_to_upload.append((content_hash, local_layout.get("size_bytes"), local_raw))

    missing = getattr(backend, "missing", None)
    missing_chunks = (
        missing([blob_key("chunk", ch) for ch in chunks_needed]) if missing else None
    )
    for hash_id in chunks_needed:
        key = blob_key("chunk", hash_id)
        present = key not in missing_chunks if missing_chunks is not None else backend.exists(key)
        local = repo.has_raw_blob("chunk", hash_id)
        if present:
            report["chunks_skipped"] += 1
            if local:
                report["bytes_deduplicated"] += len(repo.export_raw_blob("chunk", hash_id))
            continue
        if not local:
            raise RuntimeError(
                f"Required chunk {hash_id} is unavailable locally and on the remote."
            )
        raw = repo.export_raw_blob("chunk", hash_id)
        backend.put(key, raw)
        report["chunks_transferred"] += 1
        report["bytes_transferred"] += len(raw)

    for content_hash, expected_size, raw in layouts_to_upload:
        key = blob_key("layout", content_hash)
        try:
            backend.put(key, raw)
            report["layouts_transferred"] += 1
            report["bytes_transferred"] += len(raw)
        except (FileExistsError, RemoteHttpError) as exc:
            if isinstance(exc, RemoteHttpError) and exc.status_code != 409:
                raise
            winner = json.loads(backend.get(key))
            if (
                winner.get("content_hash") != content_hash
                or winner.get("size_bytes") != expected_size
            ):
                raise RuntimeError(f"Concurrent remote layout mismatch for {content_hash}.")
            for chunk in layout_chunk_hashes(winner):
                if not backend.exists(blob_key("chunk", chunk)):
                    raise RuntimeError(
                        f"Concurrent remote layout for {content_hash} is missing chunk {chunk}."
                    )
            report["layouts_skipped"] += 1
            report["bytes_deduplicated"] += len(raw)

    for hash_id in inventory["objects"]:
        key = blob_key("object", hash_id)
        local = repo.has_raw_blob("object", hash_id)
        if backend.exists(key):
            report["objects_skipped"] += 1
            if local:
                report["bytes_deduplicated"] += len(repo.export_raw_blob("object", hash_id))
            continue
        if not local:
            raise RuntimeError(
                f"Required object {hash_id} is unavailable locally and on the remote."
            )
        raw = repo.export_raw_blob("object", hash_id)
        backend.put(key, raw)
        report["objects_transferred"] += 1
        report["bytes_transferred"] += len(raw)


def layout_chunk_hashes(layout: dict) -> list[str]:
    encoding = layout["encoding"]
    if encoding in {"raw-cdc", "polymesh-delta-v1", "ugrid-v1"}:
        return [chunk["hash"] for chunk in layout["chunks"]]
    if encoding == "mesh-cells-v1":
        return [
            layout["head"]["hash"],
            *(cell["geom"] for cell in layout["cells"]),
            *(chunk["hash"] for chunk in layout["aux"].get("chunks", [])),
            *(chunk["hash"] for chunk in layout["ord"].get("chunks", [])),
        ]
    raise ValueError(f"Unknown layout encoding: {encoding}")


def download_revision(repo, backend, tip, lazy, report):
    reused = {"chunk": set(), "layout": set(), "object": set()}

    def ensure(kind, hash_id):
        if repo.has_raw_blob(kind, hash_id):
            reused[kind].add(hash_id)
            raw = repo.export_raw_blob(kind, hash_id)
            report[kind + "s_skipped"] += 1
            report["bytes_deduplicated"] += len(raw)
            return raw
        raw = backend.get(blob_key(kind, hash_id))
        repo.import_raw_blob(kind, hash_id, raw)
        report[kind + "s_transferred"] += 1
        report["bytes_transferred"] += len(raw)
        return raw

    visited, derivations = set(), set()
    layouts = {}
    pending = [checked_hash(tip)]

    def register(artifact_id, defer):
        artifact = json.loads(ensure("object", artifact_id))
        content = checked_hash(artifact["content_hash"])
        layouts[content] = layouts.get(content, True) and defer

    while pending:
        snapshot_id = checked_hash(pending.pop())
        if snapshot_id in visited:
            continue
        snapshot = json.loads(ensure("object", snapshot_id))
        visited.add(snapshot_id)
        pending.extend(snapshot["parents"])
        tree = json.loads(ensure("object", snapshot["tree_id"]))
        for entry in tree["entries"]:
            register(entry["artifact_id"], lazy and entry["hydration"] == "lazy")
        for derivation_id in snapshot["derivations"]:
            if derivation_id in derivations:
                continue
            derivation = json.loads(ensure("object", derivation_id))
            derivations.add(derivation_id)
            for artifact_id in (*derivation["inputs"].values(), *derivation["outputs"].values()):
                register(artifact_id, False)

    seen_chunks = set()
    for content, defer in sorted(layouts.items(), key=lambda item: item[1]):
        pending_layout_raw = None
        if repo.has_raw_blob("layout", content):
            local_raw = repo.export_raw_blob("layout", content)
            layout = json.loads(local_raw)
            local_ok = defer or all(
                repo.has_raw_blob("chunk", ch) or backend.exists(blob_key("chunk", ch))
                for ch in layout_chunk_hashes(layout)
            )
            if local_ok:
                reused["layout"].add(content)
                report["layouts_skipped"] += 1
                report["bytes_deduplicated"] += len(local_raw)
            else:
                pending_layout_raw = backend.get(blob_key("layout", content))
                layout = json.loads(pending_layout_raw)
        else:
            pending_layout_raw = backend.get(blob_key("layout", content))
            layout = json.loads(pending_layout_raw)
        for chunk in layout_chunk_hashes(layout):
            if chunk in seen_chunks:
                continue
            seen_chunks.add(chunk)
            if defer and not repo.has_raw_blob("chunk", chunk):
                report["lazy_chunks_deferred"] += 1
            else:
                ensure("chunk", chunk)
        if pending_layout_raw is not None:
            repo.import_raw_blob("layout", content, pending_layout_raw)
            report["layouts_transferred"] += 1
            report["bytes_transferred"] += len(pending_layout_raw)

    for kind, hash_ids in reused.items():
        repo._confirm_raw_blobs(kind, sorted(hash_ids))
    for snapshot_id in visited:
        repo.index_imported_snapshot(snapshot_id)
    for derivation_id in derivations:
        repo.index_imported_derivation(derivation_id)


@contextmanager
def transfer_pin(repo, target):
    owner = f"remote-transfer:{uuid4()}"
    repo.pin_gc(owner, "snapshot", target)
    try:
        yield
    finally:
        repo.unpin_gc(owner)
