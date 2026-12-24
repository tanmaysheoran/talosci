import json

from fastapi import HTTPException

from talos_ci.server.workspaces import safe_path
from talos_ci.vcs import TalosRepository

MAX_MEMO_PATHS = 65_536
MAX_MEMO_CHARS = 8 * 1024 * 1024


def verified_inventory(repository: TalosRepository, target: str) -> dict:
    preflight = json.loads(repository._native._preflight_publication_json(target))
    inventory = preflight["inventory"]
    if inventory["snapshot_id"] != target:
        raise HTTPException(422, "Push target is not a snapshot.")
    if preflight["missing"] is not None:
        raise HTTPException(422, f"Push is missing referenced {preflight['missing']} data.")
    _check_historical_paths(repository, inventory["snapshots"])
    for kind in ("chunk", "layout", "object"):
        repository._confirm_raw_blobs(kind, inventory[kind + "s"])
    return inventory


def _check_historical_paths(repository: TalosRepository, snapshots: list[str]) -> None:
    root = repository.root
    accepted: set[str] = set()
    remaining = MAX_MEMO_CHARS
    for snapshot in snapshots:
        for entry in repository.snapshot_tree(snapshot)["entries"]:
            path = entry["path"]
            if path in accepted:
                continue
            safe_path(root, path)
            if len(accepted) < MAX_MEMO_PATHS and len(path) <= remaining:
                accepted.add(path)
                remaining -= len(path)
