"""Pinned large inputs for the CUDA comparison. Read only the public data needed."""

import hashlib
import json
import shutil
import struct
import sys
import tarfile
from urllib.request import urlopen

from formats import unpack
from geometry import ROOT, sha256
from workflows import read

# The largest published binary UGRID variants on NASA's bump3d_grids page.
NASA = "https://www.nasa.gov/wp-content/uploads/2026/01/"
GRIDS = {
    "nasa_hex33": (
        "grid33x353x161-vol-b8-ugrid.zip?emrc=696f8b38d0df8",
        "27e2d318a53d682e83c32b023653b8f61c27c451fdaf11e8a9779dc4e99a8169",
        "1a9e85f311485490a514a0bc53830a16f2eef208143a0a2233a093a3a1424c03",
    ),
    "nasa_tet33": (
        "tetgrid33x353x161-vol-b8-ugrid.zip?emrc=696f8b38d1fa1",
        "ddd50bf81a593f8cde1c13df5c169b62500a3877bd711fd0543ddf5484c06c1e",
        "507541ea1e6452f141c11634a1f27dde28b124a7c00c7ae8dea22b36cd9442f0",
    ),
}
MEMBER = "./Case_2a_DrivAer_Notchback_deflectors_COARSE/constant/polyMesh/points"


def drivaer_points(corpus, work):
    """Reframe all XYZ bytes, without converting floats or including topology."""
    manifest = json.loads((ROOT / "corpus/manifest.json").read_text())
    spec = next(e for e in manifest["entries"] if "Case_2b_DrivAer" in e["path"])
    original = read("results/full")["target"]["points"]
    archive = corpus / spec["path"]
    source = archive.open("rb") if archive.exists() else urlopen(spec["url"], timeout=180)
    model = work / "drivaer-2b-xyz.lb8.ugrid"
    # This pinned member is first among the large files in the compressed tar.
    # End the stream after it and validate its own SHA-256, not the partial tar.
    with source, tarfile.open(fileobj=source, mode="r|gz", bufsize=1 << 20) as tar:
        member = next(m for m in tar if m.name == MEMBER)
        if not member.isfile() or member.size != original["size"]:
            raise ValueError("Wrong DrivAer points member")
        with tar.extractfile(member) as points, model.open("xb") as output:
            header = points.read(1509)
            count = 73_330_446
            if not header.endswith(f"\n{count}\n(".encode()):
                raise ValueError("Unexpected DrivAer header")
            digest = hashlib.sha256(header)
            output.write(struct.pack("<7I", count, 0, 0, 0, 0, 0, 0))
            left = count * 24
            while left:
                block = points.read(min(left, 1 << 20))
                if not block:
                    raise EOFError("Incomplete DrivAer coordinate payload")
                digest.update(block)
                output.write(block)
                left -= len(block)
            digest.update(points.read())
            if digest.hexdigest() != original["sha256"]:
                raise ValueError("DrivAer points SHA-256 mismatch")
    return model, {
        "source": spec["url"],
        "member": MEMBER,
        "member_sha256": original["sha256"],
        "synthetic": False,
        "derivation": "All 2b XYZ bytes in original order, points-only lb8 UGRID; no topology",
    }


def large_inputs(corpus, work):
    for name, (path, zip_hash, member_hash) in GRIDS.items():
        print(f"Preparing {name}", file=sys.stderr, flush=True)
        archive = work / path.split("?")[0]
        with urlopen(NASA + path, timeout=120) as response, archive.open("xb") as output:
            shutil.copyfileobj(response, output, 1 << 20)
        if sha256(archive) != zip_hash:
            raise ValueError(f"Wrong NASA ZIP: {name}")
        model = unpack(archive, work)
        if sha256(model) != member_hash:
            raise ValueError(f"Wrong NASA member: {name}")
        yield name, model, {"synthetic": False, "source": NASA + path, "zip_sha256": zip_hash}
    print("Preparing DrivAer 2b XYZ (73,330,446 points)", file=sys.stderr, flush=True)
    model, meta = drivaer_points(corpus, work)
    yield "drivaer_2b_xyz_only", model, meta
