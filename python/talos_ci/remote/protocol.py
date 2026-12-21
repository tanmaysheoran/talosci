"""Remote references and validated CAS keys."""

import re
from dataclasses import dataclass

_HASH = re.compile(r"[0-9a-f]{64}\Z")
_REF_PART = re.compile(r"[a-zA-Z0-9_.-]+\Z")


@dataclass(frozen=True)
class RefObservation:
    tip: str | None
    version: str | None = None


def checked_hash(value: str) -> str:
    if not isinstance(value, str) or not _HASH.fullmatch(value):
        raise ValueError(f"Invalid remote hash: {value!r}")
    return value


def checked_ref(name: str) -> str:
    for prefix in ("refs/heads/", "refs/tags/"):
        if name.startswith(prefix):
            parts = name.removeprefix(prefix).split("/")
            if all(
                _REF_PART.fullmatch(part) and part not in {".", ".."} and not part.endswith(".lock")
                for part in parts
            ):
                return name
    raise ValueError(f"Invalid remote ref: {name!r}")


def blob_key(kind: str, hash_id: str) -> str:
    hash_id = checked_hash(hash_id)
    return f"{kind}s/{hash_id[:2]}/{hash_id}"


def checked_tag(record: dict, name: str) -> dict:
    checked_ref(f"refs/tags/{name}")
    if record["name"] != name:
        raise ValueError(f"Remote tag '{name}' has a mismatched name.")
    checked_hash(record["target"])
    annotation = record.get("annotation")
    if annotation is not None and (
        set(annotation) != {"creator", "created_at", "message"}
        or not all(isinstance(value, str) for value in annotation.values())
    ):
        raise ValueError(f"Invalid annotation on remote tag '{name}'.")
    return {"name": name, "target": record["target"], "annotation": annotation}
