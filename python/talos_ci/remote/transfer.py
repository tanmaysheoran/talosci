"""Transfer verified content-addressed snapshots and their dependencies."""

import json
from contextlib import contextmanager
from itertools import islice
from uuid import uuid4

from talos_ci.remote.http import RemoteHttpError
from talos_ci.remote.protocol import blob_key, checked_hash

_LENGTH_BATCH = 1024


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
    skipped_chunks: dict[str, int] = {}
    layouts_to_upload = []
    stored_lengths = getattr(repo, "_stored_lengths", None)
    pending_lengths: dict[str, int] = {}

    def count_pending(kind):
        if pending_lengths:
            hashes = list(pending_lengths)
            lengths = stored_lengths(kind, hashes)
            report["bytes_deduplicated"] += sum(
                size * pending_lengths[hash_id]
                for hash_id, size in zip(hashes, lengths, strict=True)
                if size is not None
            )
            pending_lengths.clear()

    def count_skipped(kind, hash_id, count=1):
        if stored_lengths is None:
            if repo.has_raw_blob(kind, hash_id):
                report["bytes_deduplicated"] += len(repo.export_raw_blob(kind, hash_id))
        else:
            pending_lengths[hash_id] = pending_lengths.get(hash_id, 0) + count
            if len(pending_lengths) == _LENGTH_BATCH:
                count_pending(kind)

    def skip_chunk(hash_id):
        skipped_chunks[hash_id] = skipped_chunks.get(hash_id, 0) + 1
        report["chunks_skipped"] += 1
        if stored_lengths is None:
            count_skipped("chunk", hash_id)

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
                        skip_chunk(chunk)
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
        if present:
            skip_chunk(hash_id)
            continue
        if not repo.has_raw_blob("chunk", hash_id):
            raise RuntimeError(
                f"Required chunk {hash_id} is unavailable locally and on the remote."
            )
        raw = repo.export_raw_blob("chunk", hash_id)
        backend.put(key, raw)
        report["chunks_transferred"] += 1
        report["bytes_transferred"] += len(raw)

    if stored_lengths is not None:
        for hash_id, count in skipped_chunks.items():
            count_skipped("chunk", hash_id, count)
        count_pending("chunk")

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
        if backend.exists(key):
            report["objects_skipped"] += 1
            count_skipped("object", hash_id)
            continue
        if not repo.has_raw_blob("object", hash_id):
            raise RuntimeError(
                f"Required object {hash_id} is unavailable locally and on the remote."
            )
        raw = repo.export_raw_blob("object", hash_id)
        backend.put(key, raw)
        report["objects_transferred"] += 1
        report["bytes_transferred"] += len(raw)

    count_pending("object")


def layout_chunk_hashes(layout: dict) -> list[str]:
    encoding = layout["encoding"]
    if encoding in {"raw-cdc", "polymesh-delta-v1", "ugrid-v1", "adaptive-streams-v1"}:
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
    stored_lengths = getattr(repo, "_stored_lengths", None)

    def ensure_object(hash_id):
        if repo.has_raw_blob("object", hash_id):
            reused["object"].add(hash_id)
            raw = repo.export_raw_blob("object", hash_id)
            report["objects_skipped"] += 1
            report["bytes_deduplicated"] += len(raw)
            return raw
        raw = backend.get(blob_key("object", hash_id))
        repo.import_raw_blob("object", hash_id, raw)
        report["objects_transferred"] += 1
        report["bytes_transferred"] += len(raw)
        return raw

    def accept_chunk(hash_id, length, defer):
        if length is not None:
            reused["chunk"].add(hash_id)
            report["chunks_skipped"] += 1
            report["bytes_deduplicated"] += length
        elif defer:
            report["lazy_chunks_deferred"] += 1
        else:
            raw = backend.get(blob_key("chunk", hash_id))
            repo.import_raw_blob("chunk", hash_id, raw)
            report["chunks_transferred"] += 1
            report["bytes_transferred"] += len(raw)

    visited, derivations = set(), set()
    layouts = {}
    pending = [checked_hash(tip)]

    artifact_metadata = {}

    def register(artifact_id, defer):
        if artifact_id in artifact_metadata:
            content, length = artifact_metadata[artifact_id]
            reused["object"].add(artifact_id)
            report["objects_skipped"] += 1
            report["bytes_deduplicated"] += length
        else:
            raw = ensure_object(artifact_id)
            content = checked_hash(json.loads(raw)["content_hash"])
            if len(artifact_metadata) < 8192:
                artifact_metadata[artifact_id] = content, len(raw)
        layouts[content] = layouts.get(content, True) and defer

    while pending:
        snapshot_id = checked_hash(pending.pop())
        if snapshot_id in visited:
            continue
        snapshot = json.loads(ensure_object(snapshot_id))
        visited.add(snapshot_id)
        pending.extend(snapshot["parents"])
        tree = json.loads(ensure_object(snapshot["tree_id"]))
        for entry in tree["entries"]:
            register(entry["artifact_id"], lazy and entry["hydration"] == "lazy")
        for derivation_id in snapshot["derivations"]:
            if derivation_id in derivations:
                continue
            derivation = json.loads(ensure_object(derivation_id))
            derivations.add(derivation_id)
            for artifact_id in (*derivation["inputs"].values(), *derivation["outputs"].values()):
                register(artifact_id, False)

    seen_chunks = set()

    def unseen_chunks(chunks):
        for chunk in chunks:
            if chunk not in seen_chunks:
                seen_chunks.add(chunk)
                yield checked_hash(chunk)

    for content, defer in sorted(layouts.items(), key=lambda item: item[1]):
        pending_layout_raw = None
        if repo.has_raw_blob("layout", content):
            local_raw = repo.export_raw_blob("layout", content)
            chunks = layout_chunk_hashes(json.loads(local_raw))
            local_ok = defer or all(
                repo.has_raw_blob("chunk", ch) or backend.exists(blob_key("chunk", ch))
                for ch in chunks
            )
            if local_ok:
                reused["layout"].add(content)
                report["layouts_skipped"] += 1
                report["bytes_deduplicated"] += len(local_raw)
        else:
            local_ok = False
        if not local_ok:
            pending_layout_raw = backend.get(blob_key("layout", content))
            chunks = layout_chunk_hashes(json.loads(pending_layout_raw))
        pending_chunks = unseen_chunks(chunks)
        while batch := list(islice(pending_chunks, _LENGTH_BATCH)):
            if stored_lengths is None:
                for chunk in batch:
                    length = (
                        len(repo.export_raw_blob("chunk", chunk))
                        if repo.has_raw_blob("chunk", chunk)
                        else None
                    )
                    accept_chunk(chunk, length, defer)
            else:
                for chunk, length in zip(batch, stored_lengths("chunk", batch), strict=True):
                    accept_chunk(chunk, length, defer)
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
