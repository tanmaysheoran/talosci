from __future__ import annotations

import stat
from collections.abc import Iterable
from dataclasses import dataclass
from pathlib import PurePosixPath


@dataclass(frozen=True)
class Entry:
    path: str
    mode: int
    data: bytes = b""
    device: tuple[int, int] = (0, 0)


def file(path: str, data: bytes, mode: int = 0o644) -> Entry:
    return Entry(path, stat.S_IFREG | mode, data)


def link(path: str, target: str) -> Entry:
    return Entry(path, stat.S_IFLNK | 0o777, target.encode())


def console() -> Entry:
    return Entry("dev/console", stat.S_IFCHR | 0o600, device=(5, 1))


def _header(entry: Entry, inode: int, name: bytes) -> bytes:
    fields = (inode, entry.mode, 0, 0, 1, 0, len(entry.data), 0, 0, *entry.device, len(name) + 1, 0)
    return b"070701" + b"".join(b"%08X" % field for field in fields)


def _padded(data: bytes, boundary: int = 4) -> bytes:
    return data + b"\0" * (-len(data) % boundary)


def pack(entries: Iterable[Entry]) -> bytes:
    listed: dict[str, Entry] = {}
    for entry in entries:
        for parent in reversed(PurePosixPath(entry.path).parents):
            if str(parent) != ".":
                listed.setdefault(str(parent), Entry(str(parent), stat.S_IFDIR | 0o755))
        listed[entry.path] = entry
    parts = []
    for inode, entry in enumerate([*listed.values(), Entry("TRAILER!!!", 0)], start=1):
        name = entry.path.encode()
        parts.append(_padded(_header(entry, inode, name) + name + b"\0"))
        parts.append(_padded(entry.data))
    return _padded(b"".join(parts), 512)
