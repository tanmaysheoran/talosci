import gzip
import hashlib
import json
import math
import mmap
import re
import shutil
import struct
import tarfile
import urllib.request
from collections import defaultdict
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ASCII_SHA = "8c4addcd9a36847ee1d4004165743e40ec78426f7c2a25df70f06670343bac8f"
BINARY_SHA = "a6bcc3ff6463878f4a4d3061c3e1ad95879ac79e245e08196e335dccd320bb99"
RECORD = struct.Struct("<12fH")
POINT = struct.Struct("<3d")
WORD = struct.Struct("<I")


def sha(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def fetch(path, item):
    if not path.exists():
        with urllib.request.urlopen(item["url"], timeout=120) as src, path.open("xb") as out:
            remaining = item["bytes"]
            while block := src.read(min(1 << 20, remaining + 1)):
                remaining -= len(block)
                if remaining < 0:
                    raise ValueError("Download exceeded manifest length")
                out.write(block)
    if path.stat().st_size != item["bytes"] or sha(path) != item["sha256"]:
        raise ValueError(f"Incorrect download: {item['path']}")


def extract(archive, folder, expected):
    names = {"boundary", "points", "faces"}
    folder.mkdir()
    with tarfile.open(archive, "r|gz", bufsize=1 << 20) as tar:
        for member in tar:
            name = Path(member.name).name
            if name not in names or not member.name.endswith(f"/constant/polyMesh/{name}"):
                continue
            if not member.isfile() or member.size != expected[name]["size"]:
                raise ValueError(f"Unexpected archive entry: {member.name}")
            with tar.extractfile(member) as src, (folder / name).open("xb") as out:
                shutil.copyfileobj(src, out, 1 << 20)
    for name in names:
        if sha(folder / name) != expected[name]["sha256"]:
            raise ValueError(f"Wrong OpenFOAM member: {name}")


def deflectors(raw, folder):
    if hashlib.sha256(raw).hexdigest() != ASCII_SHA:
        raise ValueError("Unexpected deflector STL")
    lines = raw.splitlines()
    count = 14746
    base = bytearray(struct.pack("<80sI", b"DrivAer deflectors", count))
    for start in range(2, len(lines) - 1, 7):
        normal = [float(x) for x in lines[start].split()[2:]]
        vertices = [float(x) for row in lines[start + 2 : start + 5] for x in row.split()[1:]]
        base.extend(RECORD.pack(*normal, *vertices, 0))
    if hashlib.sha256(base).hexdigest() != BINARY_SHA:
        raise ValueError("Deflector conversion changed")
    folder.mkdir()
    (folder / "0-original.stl").write_bytes(base)
    moved = base.copy()
    for side, name in [(False, "1-one-side"), (True, "2-both-sides")]:
        for offset in range(84, len(base), RECORD.size):
            fields = list(RECORD.unpack_from(base, offset))
            if any((y > 0) != side for y in fields[4:12:3]):
                continue
            for i in (5, 8, 11):
                fields[i] += 0.001
            RECORD.pack_into(moved, offset, *fields)
        (folder / f"{name}.stl").write_bytes(moved)
    with (folder / "3-reverse.stl").open("xb") as out:
        out.write(moved[:84])
        for end in range(len(base), 84, -RECORD.size):
            out.write(moved[end - RECORD.size : end])
    (folder / "4-revert.stl").write_bytes(base)


def binary_list(data, start, width):
    match = re.search(rb"\b(\d+)\s*\(", data[start : start + 4096])
    if not match:
        raise ValueError("Missing binary list")
    count = int(match[1])
    offset = start + match.end()
    end = offset + count * width
    if not re.match(rb"\s*\)", data[end : end + 64]):
        raise ValueError("Incorrect binary list length")
    return offset, count, end


def triangle(a, b, c):
    x, y, z = b[0] - a[0], b[1] - a[1], b[2] - a[2]
    u, v, w = c[0] - a[0], c[1] - a[1], c[2] - a[2]
    normal = (y * w - z * v, z * u - x * w, x * v - y * u)
    length = math.sqrt(sum(t * t for t in normal))
    nx, ny, nz = (t / length for t in normal) if length else (0, 0, 0)
    return RECORD.pack(nx, ny, nz, *a, *b, *c, 0)


def export(points, faces, ranges, output):
    coords, vertices, _ = binary_list(points, 0, POINT.size)
    offsets, n, end = binary_list(faces, 0, WORD.size)
    labels, count, _ = binary_list(faces, end, WORD.size)

    def vertex(i):
        index = WORD.unpack_from(faces, labels + i * WORD.size)[0]
        if index >= vertices:
            raise ValueError("Invalid point index")
        return POINT.unpack_from(points, coords + index * POINT.size)

    written = 0
    with output.open("xb") as out:
        out.write(struct.pack("<80sI", b"DrivAer", 0))
        for start, length in ranges:
            if not 0 <= start < start + length < n:
                raise ValueError("Invalid face range")
            for face in range(start, start + length):
                a, b = struct.unpack_from("<II", faces, offsets + face * WORD.size)
                if b > count or b - a < 3:
                    raise ValueError("Invalid face labels")
                first, previous = vertex(a), vertex(a + 1)
                for i in range(a + 2, b):
                    current = vertex(i)
                    out.write(triangle(first, previous, current))
                    previous = current
                    written += 1
        out.seek(80)
        out.write(WORD.pack(written))
    return written


def component(name):
    if name.startswith(("Body_", "Closed_Grill_", "CTRL_SURFACE_")):
        return "body"
    if name.startswith("Tires_"):
        return name.lower().replace("_", "-")
    if name.startswith(("Brake_Disc_", "Rims_", "Tire_Plinth_", "Wheel_Support_")):
        return "hardware-front" if "front" in name else "hardware-rear"
    if name.startswith(("Engine_", "Exhaust_", "Mirrors_", "Notchback_", "OCDA_", "Powertrain")):
        return "notchback-underbody"
    raise ValueError(f"Unknown patch: {name}")


def vehicle(folder, root, tag):
    boundary = (folder / "boundary").read_text()
    patches = re.findall(
        r"(\w+)\s*\{\s*type\s+(\w+);\s*startFace\s+(\d+);\s*nFaces\s+(\d+);", boundary
    )
    if len(patches) != {"2a": 60, "2b": 61}[tag]:
        raise ValueError("Incomplete boundary list")
    groups = defaultdict(list)
    for name, kind, start, count in patches:
        if name.startswith("domain_"):
            continue
        if kind != "wall":
            raise ValueError(f"Unexpected patch type: {kind}")
        groups[component(name)].append((int(start), int(count)))
    triangles = {}
    with (
        (folder / "points").open("rb") as p,
        (folder / "faces").open("rb") as f,
        mmap.mmap(p.fileno(), 0, access=mmap.ACCESS_READ) as points,
        mmap.mmap(f.fileno(), 0, access=mmap.ACCESS_READ) as faces,
    ):
        for name, ranges in groups.items():
            path = root / name
            path.mkdir(exist_ok=True)
            triangles[name] = export(points, faces, ranges, path / f"{tag}.stl")
    if sum(triangles.values()) != {"2a": 11003494, "2b": 11100106}[tag]:
        raise ValueError("Unexpected surface triangle count")
    return triangles


def prepare(content):
    root = content / "histories"
    root.mkdir()
    entries = json.loads((content / "manifest.json").read_text())["entries"]
    members = json.loads((content / "full.json").read_text())
    sources = [item for item in entries if item["set"] == "autocfd5-drivaer-coarse"]
    source = next(item for item in sources if item["format"] == "stl")
    stl = content / "deflectors.stl.gz"
    fetch(stl, source)
    original = root / Path(source["path"]).stem
    raw = gzip.decompress(stl.read_bytes())
    deflectors(raw, root / "deflectors")
    original.write_bytes(raw)

    def prepare_mesh(pair):
        tag, role = pair
        item = next(item for item in sources if f"/Case_{tag}_DrivAer_" in item["path"])
        folder = content / role
        folder.mkdir(exist_ok=True)
        archive = folder / "input.tar.gz"
        fetch(archive, item)
        extract(archive, folder / "mesh", members[role])
        return tag, folder / "mesh"

    triangles = {}
    with ThreadPoolExecutor(2) as pool:
        for tag, folder in pool.map(prepare_mesh, [("2a", "base"), ("2b", "target")]):
            triangles[tag] = vehicle(folder, root, tag)
            print(tag, triangles[tag], flush=True)
    inputs = {original.name: sha(original)}
    for folder in sorted(root.iterdir()):
        if folder.is_dir():
            inputs[folder.name] = {f.name: sha(f) for f in sorted(folder.iterdir())}
    provenance = {
        "downloads": {item["path"]: item["sha256"] for item in sources},
        "surface_triangles": triangles,
        "inputs": inputs,
    }
    (root / "sources.json").write_text(json.dumps(provenance))


if __name__ == "__main__":
    prepare(Path("/content"))
