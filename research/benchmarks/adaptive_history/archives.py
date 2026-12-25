import stat
import struct
import xml.etree.ElementTree as ET
from copy import copy
from hashlib import sha256
from io import BytesIO
from pathlib import PurePosixPath
from zipfile import ZIP_DEFLATED, ZIP_STORED, ZipFile

ARCHIVE_LIMIT = 15_000_000
EXPANDED_LIMIT = 40_000_000
CD_FIX = struct.Struct("<4s6H3I5H2I")
EOCD = struct.Struct("<4s4H2IH")
MARKER = b"<!-- Talos benchmark: localized metadata edit -->"


def read_archive(data):
    assert len(data) <= ARCHIVE_LIMIT and data.startswith(b"PK\x03\x04")
    parts = {}
    with ZipFile(BytesIO(data)) as archive:
        assert 0 < len(archive.infolist()) <= 3000
        assert sum(i.file_size for i in archive.infolist()) <= EXPANDED_LIMIT
        for item in archive.infolist():
            name = item.filename
            path = PurePosixPath(name)
            assert name == item.orig_filename and name not in parts
            assert not (path.is_absolute() or ".." in path.parts or "\\" in name or ":" in name)
            assert stat.S_IFMT(item.external_attr >> 16) in (0, stat.S_IFREG, stat.S_IFDIR)
            assert not item.flag_bits & 0x2041 and item.compress_type in (ZIP_STORED, ZIP_DEFLATED)
            parts[name] = sha256(archive.read(item)).hexdigest()
    return parts


def wire_records(data):
    with ZipFile(BytesIO(data)) as archive:
        infos = archive.infolist()
        local = sorted(infos, key=lambda item: item.header_offset)
        offsets = [info.header_offset for info in local] + [archive.start_dir]
        assert offsets[0] == 0 and offsets == sorted(set(offsets))
        records = {}
        for info, start, stop in zip(local, offsets, offsets[1:]):
            record = data[start:stop]
            assert record.startswith(b"PK\x03\x04")
            records[info.filename] = record
        directory = {}
        pos = archive.start_dir
        for info in infos:
            fixed = CD_FIX.unpack_from(data, pos)
            assert fixed[0] == b"PK\x01\x02" and fixed[-1] == info.header_offset and fixed[-4] == 0
            end = pos + CD_FIX.size + sum(fixed[10:13])
            directory[info.filename] = data[pos:end]
            pos = end
        sig, disk, cd_disk, n_disk, n_total, length, start, comment_len = EOCD.unpack_from(
            data, pos
        )
        assert (sig, disk, cd_disk, n_disk, n_total) == (
            b"PK\x05\x06",
            0,
            0,
            len(infos),
            len(infos),
        )
        assert (length, start, comment_len) == (
            pos - archive.start_dir,
            archive.start_dir,
            len(archive.comment),
        )
        assert data[pos + EOCD.size :] == archive.comment
        return records, directory, archive.comment


def assemble(records, directory, comment, order):
    local = bytearray()
    offsets = {}
    for name in order:
        offsets[name] = len(local)
        local.extend(records[name])
    table = bytearray()
    for name in order:
        entry = bytearray(directory[name])
        struct.pack_into("<I", entry, 42, offsets[name])
        table.extend(entry)
    count = len(order)
    tail = EOCD.pack(b"PK\x05\x06", 0, 0, count, count, len(table), len(local), len(comment))
    return bytes(local + table) + tail + comment


def rewrite(data, *, only=None):
    output = BytesIO()
    with (
        ZipFile(BytesIO(data)) as original,
        ZipFile(output, "w", allowZip64=False) as saved,
    ):
        saved.comment = original.comment
        for old in original.infolist():
            if only and old.filename != only:
                continue
            payload = original.read(old)
            if only:
                assert b"<!DOCTYPE" not in payload.upper() and MARKER not in payload
                left, declaration, right = payload.partition(b"?>")
                assert declaration and left.startswith(b"<?xml") and len(right) < 4096
                changed = left + declaration + b"\n" + MARKER + right
                assert ET.tostring(ET.fromstring(payload)) == ET.tostring(ET.fromstring(changed))
                payload = changed
            info = copy(old)
            saved.writestr(
                info,
                payload,
                compress_type=ZIP_STORED if info.is_dir() else ZIP_DEFLATED,
                compresslevel=6 if only else 1,
            )
    return output.getvalue()


def controlled(base, original_parts):
    yield "public-original", base, None
    yield "byte-identical-no-op", base, "Re-submit exact original ZIP bytes."
    edit_name = "[Content_Types].xml"
    records, directory, comment = wire_records(base)
    assert list(records) == list(directory)
    replacement_records, replacement_directory, _ = wire_records(rewrite(base, only=edit_name))
    records[edit_name] = replacement_records[edit_name]
    directory[edit_name] = replacement_directory[edit_name]
    edited = assemble(records, directory, comment, list(records))
    assert wire_records(edited)[0] == records
    edited_parts = read_archive(edited)
    assert edited_parts.keys() == original_parts.keys()
    assert [name for name in edited_parts if edited_parts[name] != original_parts[name]] == [
        edit_name
    ]
    yield (
        "local-metadata-edit",
        edited,
        "Insert an XML comment in [Content_Types].xml; preserve every other compressed local record.",
    )
    order = list(reversed(records))
    reordered = assemble(records, directory, comment, order)
    new_records, _, _ = wire_records(reordered)
    assert list(new_records) == order and new_records == records
    assert read_archive(reordered) == edited_parts
    yield (
        "reordered",
        reordered,
        "Reverse local and central-directory order; preserve each byte of every local record.",
    )
    resaved = rewrite(reordered)
    assert read_archive(resaved) == edited_parts
    assert list(wire_records(resaved)[0]) == order
    yield (
        "archive-resave",
        resaved,
        "Repack with DEFLATE level 1; preserve uncompressed member contents and member order.",
    )
