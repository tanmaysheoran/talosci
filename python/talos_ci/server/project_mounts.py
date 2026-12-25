from __future__ import annotations

import ctypes
import os
import sys
from functools import cache
from pathlib import Path


class _DarwinStatFs(ctypes.Structure):
    _fields_ = [
        ("bsize", ctypes.c_uint32),
        ("iosize", ctypes.c_int32),
        ("blocks", ctypes.c_uint64),
        ("bfree", ctypes.c_uint64),
        ("bavail", ctypes.c_uint64),
        ("files", ctypes.c_uint64),
        ("ffree", ctypes.c_uint64),
        ("fsid", ctypes.c_int32 * 2),
        ("owner", ctypes.c_uint32),
        ("type", ctypes.c_uint32),
        ("flags", ctypes.c_uint32),
        ("fssubtype", ctypes.c_uint32),
        ("fstypename", ctypes.c_char * 16),
        ("mntonname", ctypes.c_char * 1024),
        ("mntfromname", ctypes.c_char * 1024),
        ("reserved", ctypes.c_uint32 * 8),
    ]


@cache
def _darwin_mount_functions():
    libc = ctypes.CDLL(None, use_errno=True)
    fstatfs = getattr(libc, "fstatfs$INODE64", None) or libc.fstatfs
    fstatfs.argtypes = (ctypes.c_int, ctypes.POINTER(_DarwinStatFs))
    getmntinfo = getattr(libc, "getmntinfo$INODE64", None) or libc.getmntinfo
    getmntinfo.argtypes = (ctypes.POINTER(ctypes.POINTER(_DarwinStatFs)), ctypes.c_int)
    return fstatfs, getmntinfo


def mount_identity(fd: int) -> int | tuple[int, int]:
    if sys.platform == "darwin":
        statfs, _ = _darwin_mount_functions()
        data = _DarwinStatFs()
        if statfs(fd, ctypes.byref(data)) != 0:
            raise OSError(ctypes.get_errno(), "Mount identity is unavailable")
        return tuple(data.fsid)
    with open(f"/proc/self/fdinfo/{fd}", encoding="ascii") as details:
        for line in details:
            if line.startswith("mnt_id:"):
                return int(line.split()[1])
    raise OSError("Mount identity is unavailable")


def has_mounts(root: Path) -> bool:
    prefix = os.fsencode(root) + b"/"
    if sys.platform == "darwin":
        _, getmntinfo = _darwin_mount_functions()
        pointer = ctypes.POINTER(_DarwinStatFs)()
        count = getmntinfo(ctypes.byref(pointer), 2)
        if count <= 0:
            raise OSError(ctypes.get_errno(), "Mount table is unavailable")
        return any(
            point == prefix[:-1] or point.startswith(prefix)
            for point in (row.mntonname for row in pointer[:count])
        )
    with open("/proc/self/mountinfo", "rb") as mounts:
        for line in mounts:
            point = line.split()[4]
            for source, decoded in ((b"\\040", b" "), (b"\\011", b"\t"), (b"\\012", b"\n"), (b"\\134", b"\\")):
                point = point.replace(source, decoded)
            if point == prefix[:-1] or point.startswith(prefix):
                return True
    return False
