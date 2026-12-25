"""Restore stored files from the published format, using Python's zlib and the zstd command."""

import re
import subprocess
import zlib
from binascii import b2a_base64
from collections import Counter
from itertools import accumulate

from .measurement import stored_path, streams

KINDS = ("framing", "content", "deflate", "references", "base64")
NUMBERED = re.compile(rb"\x01( *=)?")


class Reader:
    def __init__(self, data):
        self.data, self.at = data, 0

    def take(self, count):
        part = self.data[self.at : self.at + count]
        assert len(part) == count, "Stream ended early"
        self.at += count
        return part

    def number(self):
        value = shift = 0
        while True:
            byte = self.take(1)[0]
            value |= (byte & 127) << shift
            if byte < 128:
                return value
            shift += 7

    def signed(self):
        value = self.number()
        return (value >> 1) ^ -(value & 1)

    def finish(self):
        assert self.at == len(self.data), "Bytes left over"


def read_chunks(store, chunks):
    """Return each chunk's bytes. One zstd process decodes every compressed frame in turn."""
    frames = [stored_path(store, chunk["hash"], ".chk").read_bytes() for chunk in chunks]
    packed = b"".join(frame[1:] for frame in frames if frame[0] == 1)
    unpacked = Reader(b"")
    if packed:
        command = ["zstd", "-dc", "--single-thread"]
        unpacked = Reader(
            subprocess.run(command, input=packed, capture_output=True, check=True).stdout
        )
    parts = []
    for chunk, frame in zip(chunks, frames, strict=True):
        assert frame[0] in (0, 1), "Unknown frame"
        part = frame[1:] if frame[0] == 0 else unpacked.take(chunk["size"])
        assert len(part) == chunk["size"]
        parts.append(part)
    unpacked.finish()
    return parts, sum(map(len, frames))


def join_planes(chunk, form):
    if form == 0:
        return chunk
    width, differences = form & ~1, form & 1
    assert width in (4, 8, 12, 16, 24), "Unknown chunk form"
    records = len(chunk) // width
    output = bytearray(chunk)
    for index in range(width):
        plane = chunk[index * records : (index + 1) * records]
        if differences:
            plane = bytes(value & 255 for value in accumulate(plane))
        output[index : records * width : width] = plane
    return bytes(output)


def number_references(text, numbers, latest):
    def number(match):
        nonlocal latest
        step = numbers.signed()
        if match[1] is not None:
            latest += step
            return b"#%d%s" % (latest, match[1])
        return b"#%d" % (latest - step)

    output = NUMBERED.sub(number, text)
    numbers.finish()
    return output


def rebuild(recipe, framing, content_chunks):
    """Return the file, the bytes each kind of segment produced and the content bytes per form."""
    recipe, framing = Reader(recipe), Reader(framing)
    forms = recipe.data[len(recipe.data) - len(content_chunks) :]
    content = Reader(b"".join(map(join_planes, content_chunks, forms)))
    output, produced = [], Counter()
    for _ in range(recipe.number()):
        kind = KINDS[recipe.take(1)[0]]
        if kind == "framing":
            part = framing.take(recipe.number())
        elif kind == "content":
            part = content.take(recipe.number())
        elif kind == "deflate":
            profile, raw, packed = recipe.take(1)[0], recipe.number(), recipe.number()
            encoder = zlib.compressobj(profile & 15, zlib.DEFLATED, -15, 9 if profile & 16 else 8)
            part = encoder.compress(content.take(raw)) + encoder.flush()
            assert len(part) == packed, "The recreated stream has another length"
        elif kind == "references":
            latest, text, numbers, length = (recipe.number() for _ in range(4))
            part = number_references(content.take(text), Reader(framing.take(numbers)), latest)
            assert len(part) == length
        else:
            part = b2a_base64(content.take(recipe.number()), newline=False)
        produced[kind] += len(part)
        output.append(part)
    assert recipe.take(len(content_chunks)) == forms
    for stream in (recipe, framing, content):
        stream.finish()
    arranged = Counter()
    for chunk, form in zip(content_chunks, forms, strict=True):
        arranged[form] += len(chunk)
    return b"".join(output), produced, arranged


def restore(store, layout):
    """Rebuild one stored file and describe how its bytes were kept."""
    parts = [read_chunks(store / "chunks", chunks) for _, chunks in streams(layout)]
    if layout["encoding"] == "raw-cdc":
        ((chunks, _),) = parts
        return b"".join(chunks), {"ordinary": layout["size_bytes"]}, {}
    (recipe, _), (framing, _), (content, _) = parts
    return rebuild(b"".join(recipe), b"".join(framing), content)
