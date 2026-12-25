"""Read Fusion document metadata and its embedded thumbnail without loading CAD code."""

import base64
import io
import re
import stat
import struct
import zipfile
import zlib

from talos_ci.server.format_scene import SceneError

MAX_MEMBERS = 1024
MAX_MEMBER = 2 << 20
MAX_EXPANDED = 128 << 20
PNG = b"\x89PNG\r\n\x1a\n"
COMPONENT = b"\x09\0\0\0Component"
GUID = re.compile(rb"[0-9a-fA-F]{8}(?:-[0-9a-fA-F]{4}){3}-[0-9a-fA-F]{12}")


def _zip_directory(data: bytes) -> int:
    offset = data.rfind(b"PK\x05\x06", max(0, len(data) - 65557))
    if offset < 0 or offset + 22 > len(data):
        raise SceneError("Missing Fusion archive directory.")
    disk, directory_disk, local_count, count, size, start, comment = struct.unpack_from(
        "<4H2IH", data, offset + 4,
    )
    if (
        disk or directory_disk or local_count != count or not 0 < count <= MAX_MEMBERS
        or not 0 < size <= MAX_MEMBER or start + size != offset
        or offset + 22 + comment != len(data)
    ):
        raise SceneError("Unsupported Fusion archive directory.")
    return count


def _members(archive: zipfile.ZipFile, count: int) -> dict[str, zipfile.ZipInfo]:
    members = {}
    expanded = 0
    normalized = set()
    for member in archive.infolist():
        name = member.filename
        parts = name.rstrip("/").split("/")
        mode = stat.S_IFMT(member.external_attr >> 16)
        if (
            not 0 < len(name) <= 256 or member.orig_filename != name
            or any(not part or part in {".", ".."} for part in parts)
            or any(ord(char) < 32 or char in "\\:" for char in name)
            or name.rstrip("/").casefold() in normalized
            or mode not in {0, stat.S_IFDIR if member.is_dir() else stat.S_IFREG}
            or member.flag_bits & 1
            or member.compress_type not in {zipfile.ZIP_STORED, zipfile.ZIP_DEFLATED}
        ):
            raise SceneError("Unsafe Fusion archive member.")
        normalized.add(name.rstrip("/").casefold())
        members[name] = member
        expanded += member.file_size
    if len(members) != count or expanded > MAX_EXPANDED:
        raise SceneError("Fusion archive exceeds its bounds.")
    return members


def _read(archive: zipfile.ZipFile, member: zipfile.ZipInfo | None) -> bytes:
    if member is None or member.is_dir() or not 0 < member.file_size <= MAX_MEMBER:
        raise SceneError("Missing or oversized Fusion archive member.")
    with archive.open(member) as stream:
        data = stream.read(MAX_MEMBER + 1)
    if len(data) != member.file_size:
        raise SceneError("Fusion archive member size is invalid.")
    return data


def _thumbnail(data: bytes, *, max_dim: int = 1024) -> tuple[bytes, int, int]:
    if not data.startswith(PNG):
        raise SceneError("Fusion preview is not a PNG.")
    offset = len(PNG)
    output = bytearray(PNG)
    compressed = bytearray()
    row = height = width = 0
    chunk_count = 0
    after_data = False
    while offset + 12 <= len(data):
        length, kind = struct.unpack_from(">I4s", data, offset)
        end = offset + 12 + length
        chunk_count += 1
        if end > len(data) or chunk_count > 256 or not kind.isalpha():
            break
        payload = data[offset + 8:end - 4]
        if zlib.crc32(data[offset + 4:end - 4]) != struct.unpack_from(">I", data, end - 4)[0]:
            break
        if kind == b"IHDR" and chunk_count == 1 and length == 13:
            width, height, depth, color, compression, filtering, interlace = struct.unpack(
                ">IIBBBBB", payload,
            )
            if (
                not 0 < width <= max_dim or not 0 < height <= max_dim or depth != 8
                or color not in {2, 6} or compression or filtering or interlace
            ):
                break
            row = 1 + width * (3 if color == 2 else 4)
        elif not row:
            break
        elif kind == b"IDAT" and not after_data:
            compressed.extend(payload)
        elif kind == b"IEND" and length == 0 and end == len(data) and compressed:
            decoder = zlib.decompressobj()
            pixels = decoder.decompress(compressed, row * height + 1)
            if (
                not decoder.eof or decoder.unused_data or len(pixels) != row * height
                or any(tag > 4 for tag in pixels[::row])
            ):
                break
            output.extend(data[offset:end])
            return bytes(output), width, height
        elif kind[0] & 32 and kind != b"tRNS":
            after_data = bool(compressed)
            offset = end
            continue
        else:
            break
        output.extend(data[offset:end])
        offset = end
    raise SceneError("Fusion preview PNG is invalid or unsupported.")


def validate_png(data: bytes, *, max_dim: int = 2048) -> tuple[bytes, int, int]:
    """Validate an embedded preview PNG against strict size, chunk, and pixel bounds."""
    return _thumbnail(data, max_dim=max_dim)


def _component_ids(meta: bytes) -> list[str]:
    ids = set()
    for match in re.finditer(COMPONENT, meta):
        tail = meta[match.end():match.end() + 64]
        state = tail[:4]
        start = 4 if state == b"\0" * 4 else 12 if state == b"\x01\0\0\0" else -1
        if start >= 0 and tail[start:start + 4] == b"$\0\0\0":
            guid = tail[start + 4:start + 40]
            if GUID.fullmatch(guid):
                ids.add(guid.decode("ascii").lower())
        if len(ids) >= 256:
            raise SceneError("Fusion component record limit exceeded.")
    return sorted(ids)


def fusion_scene(data: bytes) -> dict:
    try:
        count = _zip_directory(data)
        with zipfile.ZipFile(io.BytesIO(data)) as archive:
            members = _members(archive, count)
            manifest = _read(archive, members.get("Manifest.dat"))
            if b"\x0d\0\0\0FusionDocType\x04\0\0\0.\0f\x003\0d\0" not in manifest:
                raise SceneError("Missing Fusion design manifest marker.")
            preview_paths = [
                name for name in members
                if name.endswith("/Previews/small.png") or name == "Previews/small.png"
            ]
            if len(preview_paths) != 1:
                raise SceneError("Fusion archive has no unambiguous small.png preview.")
            preview_path = preview_paths[0]
            asset = preview_path.removesuffix("Previews/small.png")
            if asset and "FusionAssetName".encode("utf-16le") not in _read(
                archive, members.get(asset + "Manifest.dat"),
            ):
                raise SceneError("Missing Fusion asset manifest marker.")
            folders = [
                name.removesuffix("/MetaStream.dat") for name in members
                if name.startswith(asset) and name.endswith("/MetaStream.dat")
                and name.removesuffix("MetaStream.dat") + "BulkStream.dat" in members
            ]
            if not 0 < len(folders) <= 64:
                raise SceneError("Fusion archive has no supported design streams.")
            objects = []
            for folder in sorted(folders):
                meta = _read(archive, members[folder + "/MetaStream.dat"])
                bulk = _read(archive, members[folder + "/BulkStream.dat"])
                if not meta.startswith(b"\x06\0\0\0Design") or b"AssetSettings" not in bulk[:256]:
                    raise SceneError("Invalid Fusion design stream markers.")
                objects.append({
                    "id": folder, "name": folder.rsplit("/", 1)[-1],
                    "first_triangle": 0, "triangle_count": 0,
                    "properties": {"Design stream": folder, "MetaStream bytes": len(meta),
                                   "BulkStream bytes": len(bulk)},
                })
                for guid in _component_ids(meta):
                    objects.append({
                        "id": f"{folder}:{guid}", "name": f"Component {guid}",
                        "first_triangle": 0, "triangle_count": 0,
                        "properties": {"Component ID": guid, "Design stream": folder},
                    })
                    if len(objects) > 1024:
                        raise SceneError("Fusion object limit exceeded.")
            thumbnail, width, height = _thumbnail(_read(archive, members[preview_path]))
            objects.insert(0, {
                "id": "Manifest.dat", "name": "Fusion document",
                "first_triangle": 0, "triangle_count": 0,
                "properties": {
                    "Archive entries": len(members),
                    "Expanded archive bytes": sum(member.file_size for member in members.values()),
                    "BRep archive parts": sum(
                        ".blobparts/" in name.lower() and name.lower().endswith((".smb", ".smbh"))
                        for name in members
                    ),
                    "Embedded preview": preview_path, "Preview width": width, "Preview height": height,
                    "Representation": "Image only",
                },
            })
    except (zipfile.BadZipFile, NotImplementedError, RuntimeError,
            UnicodeError, OSError, EOFError, zlib.error) as exc:
        raise SceneError("Invalid Fusion archive or embedded PNG.") from exc
    return {
        "provenance": "fusion-embedded-thumbnail",
        "units": None,
        "objects": objects,
        "warnings": ["Image only. Fusion geometry, component names and hierarchy are unavailable."],
        "image_png": base64.b64encode(thumbnail).decode("ascii"),
    }
