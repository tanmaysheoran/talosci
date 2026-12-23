from __future__ import annotations

import errno
import hashlib
import mmap
import os
import shutil
import stat
import subprocess
import uuid
from pathlib import Path

from cases import FILESYSTEMS

SIZE = 2 << 30
BLOCK = 1 << 20
FORMAT = {
    "ext4": lambda path, identity: ["mkfs.ext4", "-q", "-F", "-U", identity, path],
    "xfs": lambda path, identity: ["mkfs.xfs", "-q", "-m", f"uuid={identity}", path],
}


class ImageError(RuntimeError):
    pass


def require_direct_io(directory: Path) -> None:
    probe = directory / ".direct-io"
    descriptor = os.open(probe, os.O_CREAT | os.O_EXCL | os.O_RDWR, 0o600)
    os.close(descriptor)
    try:
        descriptor = os.open(probe, os.O_RDWR | os.O_DIRECT)
        try:
            with mmap.mmap(-1, 4096) as block:
                os.write(descriptor, block)
        finally:
            os.close(descriptor)
    except OSError as exc:
        raise ImageError(f"{directory} does not support direct I/O ({exc.strerror})") from exc
    finally:
        probe.unlink()


def _require_private(path: Path) -> None:
    found = path.lstat()
    if not stat.S_ISREG(found.st_mode) or found.st_uid != os.getuid() or found.st_nlink != 1:
        raise ImageError(f"{path} is not a private regular file")


def create(path: Path, filesystem: str) -> str:
    if filesystem not in FILESYSTEMS:
        raise ImageError(f"unsupported filesystem '{filesystem}'")
    descriptor = os.open(path, os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW | os.O_RDWR, 0o600)
    try:
        os.ftruncate(descriptor, SIZE)
    finally:
        os.close(descriptor)
    _require_private(path)
    identity = str(uuid.uuid4())
    command = FORMAT[filesystem](str(path), identity)
    try:
        subprocess.run(command, check=True, capture_output=True, text=True)
    except FileNotFoundError as exc:
        raise ImageError(f"required tool '{command[0]}' is not installed") from exc
    except subprocess.CalledProcessError as exc:
        raise ImageError(f"{command[0]} failed: {exc.stderr.strip()}") from exc
    return identity


def extents(descriptor: int):
    end = os.fstat(descriptor).st_size
    offset = 0
    while offset < end:
        try:
            start = os.lseek(descriptor, offset, os.SEEK_DATA)
        except OSError as exc:
            if exc.errno == errno.ENXIO:
                return
            raise
        offset = os.lseek(descriptor, start, os.SEEK_HOLE)
        yield start // BLOCK, (offset - 1) // BLOCK


def digest(path: Path) -> str:
    total = hashlib.sha256()
    descriptor = os.open(path, os.O_RDONLY)
    try:
        total.update(b"%d\n" % os.fstat(descriptor).st_size)
        seen = -1
        for first, last in extents(descriptor):
            for index in range(max(first, seen + 1), last + 1):
                block = os.pread(descriptor, BLOCK, index * BLOCK)
                if block.count(0) != len(block):
                    total.update(b"%d\n" % index + hashlib.sha256(block).digest())
                seen = index
    finally:
        os.close(descriptor)
    return total.hexdigest()


def copy(source: Path, target: Path) -> Path:
    if target.exists():
        raise ImageError(f"{target} already exists")
    subprocess.run(["cp", "--sparse=always", "--reflink=auto", source, target], check=True)
    target.chmod(0o600)
    _require_private(target)
    return target


def preserve(source: Path, target: Path) -> bool:
    if shutil.which("zstd") is None or shutil.disk_usage(target.parent).free < SIZE:
        return False
    subprocess.run(["zstd", "-q", "-3", source, "-o", target], check=True)
    return True
