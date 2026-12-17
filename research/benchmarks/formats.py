"""Check actual model files from the corpus, including complete NASA UGRID members.

The three OpenFOAM archives use the separate directory and points benchmarks.
Each other model gets a fresh offline repository and a clean checkout after GC.
"""

import argparse
import gzip
import json
import os
import shutil
import tarfile
import tempfile
import zipfile
from pathlib import Path

from geometry import ROOT, file_info
from talos_ci import _native
from talos_ci.vcs import TalosRepository
from workflows import compare_bytes, frames, timed

KINDS = {
    "aflr3-ugrid": "mesh.ugrid",
    "blend": "cad.blender",
    "cgns": "mesh.cgns",
    "csv": "generic.text",
    "fbx": "cad.fbx",
    "fluent-cas": "mesh.fluent",
    "fluent-cas-h5": "mesh.fluent",
    "fluent-msh": "mesh.fluent",
    "fluent-msh-h5": "mesh.fluent",
    "starccm-ccm": "mesh.starccm",
    "starccm-sim": "mesh.starccm",
    "step-zip": "cad.step",
    "stl": "cad.stl",
    "vtk-legacy": "mesh.vtk",
    "vtk-xml": "mesh.vtk",
}


def unpack(path: Path, tmp: Path) -> Path:
    # Decode only the pinned single-model archives, never extract arbitrary paths.
    if path.suffix == ".tgz":
        output = tmp / path.stem
        with tarfile.open(path, "r|gz") as archive:
            member = next(m for m in archive if m.isfile())
            if member.name != output.name:
                raise ValueError(f"Unexpected member: {member.name}")
            with archive.extractfile(member) as src, output.open("xb") as dst:
                shutil.copyfileobj(src, dst)
    elif path.suffix == ".zip":
        with zipfile.ZipFile(path) as archive:
            (member,) = archive.namelist()
            output = tmp / Path(member).name
            with archive.open(member) as src, output.open("xb") as dst:
                shutil.copyfileobj(src, dst)
    elif path.suffix == ".gz":
        output = tmp / path.stem
        with gzip.open(path) as src, output.open("xb") as dst:
            shutil.copyfileobj(src, dst)
    else:
        return path
    return output


def roundtrip(root: Path, model: Path, kind: str, *, raw: bool = False) -> dict:
    expected = file_info(model)
    repo = TalosRepository.init(root, offline=True)
    del repo
    # Keep the PERRINN STL below the inspection memory budget even in raw mode.
    (root / ".talos/config.toml").write_text(
        "[repo]\noffline = true\n[codec]\nugrid = true\n[codec.mesh]\nmax_bytes = 134217728\n"
    )
    repo = TalosRepository.open(root)
    dest = root / model.name
    os.link(model, dest)
    write_s, reports = timed(repo.add, [model.name], force_raw_cdc=raw)
    (report,) = reports
    if report["kind"] != kind:
        raise ValueError(f"{model}: expected {kind}, got {report['kind']}")
    if kind == "mesh.ugrid" and report["encoding"] != ("raw-cdc" if raw else "ugrid-v1"):
        raise ValueError(f"{model}: unexpected UGRID fallback {report}")
    rev = repo.commit("Model check", author="Benchmark <bench@example.invalid>")
    dest.unlink()  # Never check out over a hard link to the corpus.
    repo.gc()
    if not repo.mesh_verify(model.name)["ok"]:
        raise ValueError(f"Failed verification: {model}")
    restore_s, _ = timed(repo.checkout, rev, force=True)
    if [entry["path"] for entry in repo.snapshot_tree(rev)["entries"]] != [model.name]:
        raise ValueError(f"Unexpected path set: {model}")
    compare_bytes(model, dest)
    if file_info(dest) != expected:
        raise ValueError(f"Reconstruction mismatch: {model}")
    result = {
        "name": model.name,
        "kind": kind,
        "encoding": report["encoding"],
        **expected,
        "framed_bytes": frames(root / ".talos/store"),
        "add_s": round(write_s, 6),
        "checkout_s": round(restore_s, 6),
        "verified": True,
    }
    if report["encoding"] == "ugrid-v1":
        result["grid"] = repo.mesh_inspect(model.name)["ugrid"]
        preview = repo.mesh_preview_at_rev(rev, model.name, max_triangles=10_000)
        count = result["grid"]["triangles"] + 2 * result["grid"]["quads"]
        if preview["original_triangle_count"] != count or not preview["indices"]:
            raise ValueError(f"Incorrect UGRID boundary: {model}")
        result["boundary_triangles"] = count
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("corpus", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--format", action="append", choices=sorted(KINDS))
    args = parser.parse_args()
    manifest = json.loads((ROOT / "corpus/manifest.json").read_text())
    results = []
    for entry in manifest["entries"]:
        fmt = entry["format"]
        if fmt == "openfoam-polymesh" or (args.format and fmt not in args.format):
            continue
        path = args.corpus.resolve() / entry["path"]
        if file_info(path) != {k: entry[k] for k in ("bytes", "sha256")}:
            raise ValueError(f"Original does not match the manifest: {path}")
        with tempfile.TemporaryDirectory(dir=args.corpus) as tmp:
            model = unpack(path, Path(tmp))
            for raw in ([True, False] if fmt == "aflr3-ugrid" else [fmt == "stl"]):
                root = Path(tmp) / ("raw" if raw else "auto")
                result = roundtrip(root, model, KINDS[fmt], raw=raw)
                results.append({"source": entry["path"], **result})
                print(f"Verified {model.name}: {result['kind']} {result['encoding']} "
                      f"{result['bytes']} -> {result['framed_bytes']} framed bytes", flush=True)
    report = {
        "native": file_info(Path(_native.__file__)),
        "rayon_threads": os.getenv("RAYON_NUM_THREADS"),
        "verification": "Fresh repository, GC, mesh verify, clean checkout, path, SHA-256 and byte comparison",
        "results": results,
    }
    args.output.write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    main()
