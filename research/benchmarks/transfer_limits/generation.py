import json
import re
from collections.abc import Iterable
from hashlib import sha256
from hmac import compare_digest

_HEX = re.compile(r"[0-9a-f]{64}")
_KINDS = ("chunk", "layout", "object")
_LISTS = ("snapshots", "objects", "layouts", "chunks", "lazy_chunks")


def _is_hex(value: object) -> bool:
    return isinstance(value, str) and _HEX.fullmatch(value) is not None


def _selection(generation: str, inventory: dict) -> dict:
    if not isinstance(generation, str) or not generation:
        raise ValueError("A scoped generation is required")
    if not isinstance(inventory, dict) or inventory.keys() != {"snapshot_id", *_LISTS}:
        raise ValueError("Invalid inventory fields")
    tip = inventory["snapshot_id"]
    if not _is_hex(tip):
        raise ValueError("Invalid snapshot ID")
    selection = {"snapshot_id": tip}
    for field in _LISTS:
        keys = inventory[field]
        if not isinstance(keys, list) or not all(_is_hex(key) for key in keys):
            raise ValueError(f"Invalid {field} keys")
        if len(keys) != len(set(keys)):
            raise ValueError(f"Duplicate {field} key")
        selection[field] = sorted(keys)
    if tip not in selection["snapshots"] or not set(selection["snapshots"]).issubset(
        selection["objects"]
    ):
        raise ValueError("Snapshot IDs must name objects and include the tip")
    if not set(selection["lazy_chunks"]).issubset(selection["chunks"]):
        raise ValueError("Lazy chunks must belong to the closure")
    return selection


def _members(selection: dict) -> Iterable[tuple[str, str]]:
    for kind in _KINDS:
        for key in selection[kind + "s"]:
            yield kind, key


def _encode(generation: str, selection: dict, records: list) -> bytes:
    return json.dumps(
        {
            "version": 1,
            "generation": generation,
            "inventory": selection,
            "members": records,
        },
        sort_keys=True,
        separators=(",", ":"),
        ensure_ascii=True,
    ).encode("ascii")


def seal(
    generation: str, inventory: dict, frames: Iterable[tuple[str, str, bytes]]
) -> tuple[bytes, str]:
    selection = _selection(generation, inventory)
    pending = set(_members(selection))
    digests = {}
    for kind, key, frame in frames:
        if not isinstance(kind, str) or not _is_hex(key) or (kind, key) not in pending:
            raise ValueError("Unexpected or duplicate typed member")
        if not isinstance(frame, bytes) or not frame:
            raise ValueError("An encoded member must be nonempty bytes")
        pending.remove((kind, key))
        digests[kind, key] = sha256(frame).hexdigest()
    if pending:
        raise ValueError("Missing typed members")
    records = [(kind, key, digests[kind, key]) for kind, key in _members(selection)]
    index = _encode(generation, selection, records)
    return index, sha256(index).hexdigest()


def matches(index: bytes, anchor: str, generation: str, inventory: dict) -> bool:
    if not isinstance(index, bytes) or not _is_hex(anchor):
        return False
    if not compare_digest(sha256(index).hexdigest(), anchor):
        return False
    try:
        selection = _selection(generation, inventory)
        document = json.loads(index)
        if not isinstance(document, dict) or not isinstance(document.get("members"), list):
            return False
        records = document["members"]
        for (kind, key), record in zip(_members(selection), records, strict=True):
            if (
                not isinstance(record, list)
                or len(record) != 3
                or record[:2] != [kind, key]
                or not _is_hex(record[2])
            ):
                return False
        return index == _encode(generation, selection, records)
    except (ValueError, RecursionError):
        return False
