import struct
from pathlib import Path


def strip(path):
    data = Path(path).read_bytes()
    out, i = [data[:8]], 8
    while i < len(data):
        size = struct.unpack(">I", data[i:i + 4])[0]
        chunk = data[i:i + 12 + size]
        if chunk[4:8] not in (b"tEXt", b"zTXt", b"iTXt", b"eXIf", b"tIME"):
            out.append(chunk)
        i += 12 + size
    Path(path).write_bytes(b"".join(out))
