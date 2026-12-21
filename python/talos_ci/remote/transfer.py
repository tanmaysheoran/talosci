"""Transfer verified content-addressed snapshots and their dependencies."""

import json
from contextlib import contextmanager
from uuid import uuid4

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
    missing = getattr(backend, "missing", None)
    missing_chunks = (
        missing([blob_key("chunk", ch) for ch in inventory["chunks"]]) if missing else None
    )

    for kind in ("chunk", "layout", "object"):
        for hash_id in inventory[kind + "s"]:
            key = blob_key(kind, hash_id)
            present = (
                key not in missing_chunks
                if kind == "chunk" and missing_chunks is not None
                else backend.exists(key)
            )
            local = repo.has_raw_blob(kind, hash_id)
            if present:
                report[kind + "s_skipped"] += 1
                if local:
                    report["bytes_deduplicated"] += len(repo.export_raw_blob(kind, hash_id))
                continue
            if not local:
                raise RuntimeError(
                    f"Required {kind} {hash_id} is unavailable locally and on the remote."
                )
            raw = repo.export_raw_blob(kind, hash_id)
            backend.put(key, raw)
            report[kind + "s_transferred"] += 1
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
    def ensure(kind, hash_id):
        if repo.has_raw_blob(kind, hash_id):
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
        for chunk in layout_chunk_hashes(json.loads(ensure("layout", content))):
            if chunk in seen_chunks:
                continue
            seen_chunks.add(chunk)
            if defer and not repo.has_raw_blob("chunk", chunk):
                report["lazy_chunks_deferred"] += 1
            else:
                ensure("chunk", chunk)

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
