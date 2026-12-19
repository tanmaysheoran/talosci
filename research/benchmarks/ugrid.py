"""Reproduce the v5 NASA storage breakdown and worker-count check on Linux."""

import argparse
import hashlib
import json
import os
import random
import struct
import subprocess
import sys
import tempfile
from collections import Counter
from pathlib import Path

from formats import unpack
from geometry import ROOT, file_info
from talos_ci.vcs import TalosRepository
from workflows import compare_bytes, read, timed


def cell_order(model, shuffled):
    """Change only the order of complete hex records. No solver fields are present."""
    data = model.read_bytes()
    n, t, q, tet, pyr, prism, h = struct.unpack_from(">7I", data)
    offset = 28 + n * 24 + q * 20
    if t or tet or pyr or prism or offset + 32 * h != len(data):
        raise ValueError("Expected the pinned double-precision hexahedral grid")
    rows = [data[i:i + 32] for i in range(offset, len(data), 32)]
    trans = Counter()
    previous = None
    for row in rows:
        labels = struct.unpack(">8I", row)
        if previous is not None:
            steps = {a - b for a, b in zip(labels, previous)}
            if len(steps) != 1:
                raise ValueError("Vertex columns did not move together")
            trans[str(steps.pop())] += 1
        previous = labels
    random.Random(20261217).shuffle(rows)
    shuffled.write_bytes(data[:offset] + b"".join(rows))
    return dict(trans)


def trial(model, root, codec):
    TalosRepository.init(root, offline=True)
    config = root / ".talos/config.toml"
    config.write_text(config.read_text().replace("ugrid = false", "ugrid = true"))
    repo = TalosRepository.open(root)
    dest = root / model.name
    os.link(model, dest)
    add, (report,) = timed(repo.add, [dest.name], force_raw_cdc=codec == "raw-cdc")
    if report["encoding"] != codec:
        raise ValueError(f"Unexpected codec: {report}")
    revision = repo.commit("probe", author="Validation <validation@example.invalid>")
    dest.unlink()
    repo.gc()
    restore, _ = timed(repo.checkout, revision, force=True)
    compare_bytes(model, dest)
    if not repo.mesh_verify(dest.name)["ok"]:
        raise ValueError("Verification failed")
    store = root / ".talos/store"
    (layout,) = (p for p in (store / "objects").rglob("*.json")
                 if json.loads(p.read_bytes())["type"] == "layout")
    chunks = {p.stem: p for p in (store / "chunks").rglob("*.chk")}
    frames = sorted((key, file_info(path)["sha256"]) for key, path in chunks.items())
    result = {
        "add": add, "restore": restore, "layout": layout.stem, "chunks": len(frames),
        "frames": hashlib.sha256(repr(frames).encode()).hexdigest(), "verified": True,
        "layout_bytes": layout.stat().st_size,
        "framed_bytes": sum(path.stat().st_size for path in chunks.values()),
    }
    if codec == "ugrid-v1":
        obj = json.loads(layout.read_bytes())
        result["blocks"] = len(obj["chunks"])
        grid = obj["grid"]
        ends = []
        end = 0
        # All benchmark inputs use double-precision XYZ and 32-bit labels.
        for field, size in [
            ("coordinates", grid["points"] * 24),
            ("triangles", grid["triangles"] * 12),
            ("quads", grid["quads"] * 16),
            ("tags", (grid["triangles"] + grid["quads"]) * 4),
            ("tetrahedra", grid["tetrahedra"] * 16),
            ("pyramids", grid["pyramids"] * 20),
            ("prisms", grid["prisms"] * 24),
            ("hexahedra", grid["hexahedra"] * 32),
        ]:
            end += size
            ends.append((field, end))
        costs = Counter()
        seen = set()
        for chunk in obj["chunks"]:
            key = chunk["hash"]
            field = next(name for name, limit in ends if chunk["offset"] < limit)
            if key not in seen:
                costs[field] += chunks[key].stat().st_size
                seen.add(key)
        if seen != chunks.keys() or end + 28 != model.stat().st_size:
            raise ValueError("Inconsistent UGRID inventory")
        result["first_reference_bytes"] = dict(costs)
    return result


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("corpus", type=Path)
    cli.add_argument("output", type=Path)
    cli.add_argument("--scratch", type=Path, default=Path("/tmp/opencode"))
    args = cli.parse_args()
    inputs = read("datasets/scale")["datasets"]["tmr_bump_points"]
    published = read("results/model-check")
    results = {}
    with tempfile.TemporaryDirectory(dir=args.scratch.resolve()) as tmp:
        for role, spec in inputs.items():
            archive = args.corpus / "scale" / spec["filename"]
            if file_info(archive) != spec["identity"]:
                raise ValueError(f"Wrong ZIP: {archive}")
            model = unpack(archive, Path(tmp))
            if file_info(model) != spec["observed"]["ugrid_input"]:
                raise ValueError(f"Wrong member: {model}")
            shuffled = model.with_name("shuffled-" + model.name)
            results[model.name] = {
                "original": file_info(model),
                "whole_file_hex_steps": cell_order(model, shuffled),
                "shuffled": {"seed": 20261217, **file_info(shuffled)},
            }
            for codec in ("raw-cdc", "ugrid-v1"):
                trials = []
                for n in (1, 4, 4, 1, 1, 4) if role == "target" else (4,):
                    # Rayon reads the environment when it creates the pool. Use a
                    # new process per trial and time only the two repository calls.
                    output = subprocess.check_output(
                        [sys.executable, Path(__file__).resolve(), "--trial", model, codec],
                        env=os.environ | {"RAYON_NUM_THREADS": str(n)}, cwd=ROOT,
                    )
                    trials.append({"threads": n, **json.loads(output)})
                first = trials[0]
                if len({(r["layout"], r["frames"]) for r in trials}) != 1:
                    raise ValueError("Workers produced different layouts or frames")
                if role == "target":
                    ref = published["nasa_fine_parallel_check"][codec][0]
                    if any(first[k] != ref[k] for k in ("layout", "frames")):
                        raise ValueError("Different frame or layout identity from the v5 build")
                print(model.name, codec, first["framed_bytes"], first.get("first_reference_bytes"))
                results[model.name][codec] = trials
                with tempfile.TemporaryDirectory(dir=tmp) as run:
                    control = trial(shuffled, Path(run), codec)
                    results[model.name]["shuffled"][codec] = control
                    print("Shuffled", model.name, codec, control["framed_bytes"],
                          control.get("first_reference_bytes"))
    args.output.write_text(json.dumps(results, indent=2) + "\n")


if __name__ == "__main__":
    if sys.argv[1:2] == ["--trial"]:
        source = Path(sys.argv[2])
        with tempfile.TemporaryDirectory(dir=source.parent) as tmp:
            print(json.dumps(trial(source, Path(tmp), sys.argv[3])))
    else:
        main()
