"""Independently check the retained DrivAer artifacts and measure whole-file Zstd."""

import argparse
import hashlib
import json
import subprocess
from pathlib import Path


def inspect(path, compress=False):
    digest = hashlib.sha256()
    size = 0
    with path.open("rb") as stream:
        while block := stream.read(2**20):
            size += len(block)
            digest.update(block)
    record = {"size": size, "sha256": digest.hexdigest()}
    if compress:
        with subprocess.Popen(
            ["zstd", "-q", "--single-thread", "-3", "-c", path], stdout=subprocess.PIPE
        ) as encoder:
            record["zstd3"] = sum(map(len, iter(lambda: encoder.stdout.read(2**20), b"")))
            if encoder.wait():
                raise RuntimeError(f"zstd failed on {path}")
    return record


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ["base", "target", "patch", "decoded", "output"]:
        parser.add_argument(name, type=Path)
    args = parser.parse_args()
    manifest = json.loads((args.patch / "manifest.json").read_text())["manifest"]
    results = {"zstd": subprocess.check_output(["zstd", "--version"], text=True).strip()}
    for key, directory in [
        ("target", args.target),
        ("base", args.base),
        ("components", args.patch),
    ]:
        files = manifest[key]
        expected = set(files) | ({"manifest.json"} if key == "components" else set())
        if {p.name for p in directory.iterdir()} != expected:
            raise ValueError(f"Unexpected inventory for {key}")
        results[key] = {}
        for name, identity in files.items():
            data = inspect(directory / name, key != "components")
            if not identity.items() <= data.items():
                raise ValueError(f"{key}/{name}: mismatch")
            results[key][name] = data
    if set(manifest["target"]) != {p.name for p in args.decoded.iterdir()}:
        raise ValueError("Unexpected decoded inventory")
    for name in manifest["target"]:
        subprocess.run(["cmp", args.target / name, args.decoded / name], check=True)
    results["verified"] = True
    results["manifest_bytes"] = (args.patch / "manifest.json").stat().st_size
    args.output.parent.mkdir(exist_ok=True, parents=True)
    args.output.write_text(json.dumps(results, indent=2) + "\n")


if __name__ == "__main__":
    main()
