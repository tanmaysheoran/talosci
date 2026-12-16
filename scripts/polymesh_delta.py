#!/usr/bin/env python3
"""Encode and verify a complete flat binary OpenFOAM polyMesh directory on Linux."""

from __future__ import annotations

import argparse
import ctypes
import hashlib
import json
import os
import re
import resource
import shutil
import stat
import subprocess
import sys
import tempfile
from pathlib import Path
from time import perf_counter

SCRIPTS = Path(__file__).resolve().parent
DEFAULT_BINARY = SCRIPTS.parent / "target/release/examples/polymesh_delta"
TOPOLOGY = {"faces", "owner", "neighbour"}
PREDICTED = TOPOLOGY | {"points"}
REQUIRED = PREDICTED | {"boundary"}
POINTS_PATCH = "points.delta"
TOPOLOGY_PATCH = "topology.delta"
MANIFEST = "manifest.json"
FORMAT = "talosci-polymesh-delta"
VERSION = 1
MAX_MANIFEST = 16 * 1024 * 1024


def check_name(name: str) -> None:
    if not name or name in {".", ".."} or any(c in name for c in "/\\\0"):
        raise ValueError(f"unsafe flat filename: {name!r}")


def inventory(root: Path) -> dict[str, Path]:
    """Read the flat regular-file inventory without following links."""
    if not stat.S_ISDIR(root.lstat().st_mode):
        raise ValueError(f"not a directory (links are unsupported): {root}")
    files = {}
    for path in sorted(root.iterdir()):
        check_name(path.name)
        info = path.lstat()
        if not stat.S_ISREG(info.st_mode) or info.st_nlink != 1:
            raise ValueError(f"expected a regular file without links or subdirectories: {path}")
        files[path.name] = path
    return files


def exact_names(actual, expected, label: str) -> None:
    missing = set(expected) - set(actual)
    extra = set(actual) - set(expected)
    if missing or extra:
        raise ValueError(
            f"{label}: file list mismatch (missing={sorted(missing)}, extra={sorted(extra)})"
        )


def identity(path: Path) -> dict:
    with path.open("rb") as stream:
        size = os.fstat(stream.fileno()).st_size
        digest = hashlib.file_digest(stream, "sha256").hexdigest()
    return {"size": size, "sha256": digest}


def identities(files: dict[str, Path]) -> dict:
    return {name: identity(path) for name, path in files.items()}


def verify(files: dict[str, Path], expected: dict, label: str) -> None:
    exact_names(files, expected, label)
    for name, path in files.items():
        if identity(path) != expected[name]:
            raise ValueError(f"{label}: identity mismatch for {name!r}")


def require_mesh(files: dict, label: str) -> None:
    missing = REQUIRED - files.keys()
    if missing:
        raise ValueError(f"{label}: missing required polyMesh files: {sorted(missing)}")


def raw_names(target: dict) -> dict[str, str]:
    return {
        name: f"raw-{index:08d}.bin" for index, name in enumerate(sorted(target.keys() - PREDICTED))
    }


def canonical(data: dict) -> bytes:
    return (json.dumps(data, sort_keys=True, separators=(",", ":")) + "\n").encode("ascii")


def manifest_bytes(body: dict) -> bytes:
    return canonical({"manifest": body, "sha256": hashlib.sha256(canonical(body)).hexdigest()})


def validate_identities(entries) -> None:
    if not isinstance(entries, dict):
        raise TypeError("manifest file identities must be an object")
    for name, entry in entries.items():
        check_name(name)
        if (
            not isinstance(entry, dict)
            or entry.keys() != {"size", "sha256"}
            or type(entry["size"]) is not int
            or entry["size"] < 0
            or not isinstance(entry["sha256"], str)
            or re.fullmatch(r"[0-9a-f]{64}", entry["sha256"]) is None
        ):
            raise ValueError(f"invalid manifest identity for {name!r}")


def read_manifest(path: Path) -> dict:
    with path.open("rb") as stream:
        raw = stream.read(MAX_MANIFEST + 1)
    if len(raw) > MAX_MANIFEST:
        raise ValueError("manifest exceeds the size limit")
    envelope = json.loads(raw)
    if not isinstance(envelope, dict) or envelope.keys() != {"manifest", "sha256"}:
        raise ValueError("invalid manifest envelope")
    body = envelope["manifest"]
    if (
        not isinstance(body, dict)
        or body.keys() != {"format", "version", "base", "target", "components"}
        or body["format"] != FORMAT
        or type(body["version"]) is not int
        or body["version"] != VERSION
    ):
        raise ValueError("unsupported patch manifest format or version")
    if raw != manifest_bytes(body):
        raise ValueError("manifest checksum mismatch or noncanonical encoding")
    for name in ("base", "target", "components"):
        validate_identities(body[name])
    for name in ("base", "target"):
        require_mesh(body[name], f"manifest {name}")
    exact_names(
        body["components"],
        {POINTS_PATCH, TOPOLOGY_PATCH, *raw_names(body["target"]).values()},
        "manifest components",
    )
    return body


def publish(staging: Path, destination: Path) -> None:
    """Atomically publish a verified directory, even if another writer races us."""
    libc = ctypes.CDLL(None, use_errno=True)
    rename = libc.renameat2
    rename.argtypes = [ctypes.c_int, ctypes.c_char_p, ctypes.c_int, ctypes.c_char_p, ctypes.c_uint]
    rename.restype = ctypes.c_int
    at_fdcwd, rename_noreplace = -100, 1
    if rename(at_fdcwd, os.fsencode(staging), at_fdcwd, os.fsencode(destination), rename_noreplace):
        error = ctypes.get_errno()
        raise OSError(error, os.strerror(error), destination)


def check_workspace(destination: Path, scratch: Path, sources: list[Path]) -> None:
    if os.path.lexists(destination):
        raise FileExistsError(f"output already exists: {destination}")
    if not destination.parent.is_dir() or not scratch.is_dir():
        raise ValueError("output parent and scratch directory must already exist")
    for source in sources:
        source = source.resolve()
        if any(path.resolve().is_relative_to(source) for path in (destination, scratch)):
            raise ValueError(f"output and scratch must be outside the input directory: {source}")


def run_stage(label: str, command: list, scratch: Path) -> None:
    start = perf_counter()
    print(f"{label} …", flush=True)
    subprocess.run(command, env={**os.environ, "TMPDIR": str(scratch)}, check=True)
    print(f"{label}: {perf_counter() - start:.2f} s", flush=True)


def print_identities(label: str, entries: dict) -> int:
    total = 0
    for name, entry in sorted(entries.items()):
        size = entry["size"]
        total += size
        print(f"{label} {name!r}: {size:,} bytes SHA-256 {entry['sha256']}")
    return total


def encode(args, scratch: Path) -> None:
    check_workspace(args.output, scratch, [args.base, args.target])
    start = perf_counter()
    base_files = inventory(args.base)
    target_files = inventory(args.target)
    require_mesh(base_files, "base")
    require_mesh(target_files, "target")
    base = identities(base_files)
    target = identities(target_files)
    print(f"Input identities: {perf_counter() - start:.2f} s", flush=True)

    with (
        tempfile.TemporaryDirectory(dir=args.output.parent, prefix=".polymesh-delta-") as stage,
        tempfile.TemporaryDirectory(dir=scratch, prefix="polymesh-scratch-") as temporary,
    ):
        patch = Path(stage) / "patch"
        patch.mkdir()
        work = Path(temporary)
        pairing = work / "pairing.u32"
        workers = ["--workers", str(args.workers)]
        run_stage(
            "Vertex pairing",
            [
                sys.executable,
                SCRIPTS / "pair-polymesh-points.py",
                base_files["points"],
                target_files["points"],
                pairing,
                *workers,
            ],
            work,
        )
        run_stage(
            "Points encode",
            [
                sys.executable,
                SCRIPTS / "benchmark_polymesh_delta.py",
                "encode",
                base_files["points"],
                target_files["points"],
                patch / POINTS_PATCH,
                *workers,
            ],
            work,
        )
        run_stage(
            "Topology encode",
            [args.binary, "encode", args.base, args.target, pairing, patch / TOPOLOGY_PATCH],
            work,
        )
        names = raw_names(target)
        for name, component in names.items():
            shutil.copyfile(target_files[name], patch / component)
        start = perf_counter()
        components = identities(inventory(patch))
        exact_names(components, {POINTS_PATCH, TOPOLOGY_PATCH, *names.values()}, "encoded patch")
        for name, component in names.items():
            if components[component] != target[name]:
                raise ValueError(f"target changed during encoding: {name!r}")
        body = {
            "format": FORMAT,
            "version": VERSION,
            "base": base,
            "target": target,
            "components": components,
        }
        raw = manifest_bytes(body)
        if len(raw) > MAX_MANIFEST:
            raise ValueError("manifest exceeds the size limit")
        (patch / MANIFEST).write_bytes(raw)
        # The patch staging directory is private until every component is accounted for.
        publish(patch, args.output)
        print(f"Patch finalization: {perf_counter() - start:.2f} s")
        total = print_identities("Patch component", components)
        print(f"Manifest: {len(raw):,} bytes; complete patch: {total + len(raw):,} bytes")


def decode(args, scratch: Path) -> None:
    check_workspace(args.output, scratch, [args.base, args.patch])
    start = perf_counter()
    patch = inventory(args.patch)
    if MANIFEST not in patch:
        raise ValueError("missing patch manifest")
    body = read_manifest(patch.pop(MANIFEST))
    base = inventory(args.base)
    verify(base, body["base"], "base")
    verify(patch, body["components"], "patch")
    print(f"Base and patch verified: {perf_counter() - start:.2f} s", flush=True)

    with (
        tempfile.TemporaryDirectory(dir=args.output.parent, prefix=".polymesh-delta-") as stage,
        tempfile.TemporaryDirectory(dir=scratch, prefix="polymesh-scratch-") as temporary,
    ):
        restored = Path(stage) / "restored"
        work = Path(temporary)
        run_stage(
            "Topology decode",
            [args.binary, "decode", args.base, patch[TOPOLOGY_PATCH], restored],
            work,
        )
        exact_names(inventory(restored), TOPOLOGY, "topology decoder output")
        run_stage(
            "Points decode",
            [
                sys.executable,
                SCRIPTS / "benchmark_polymesh_delta.py",
                "decode",
                base["points"],
                patch[POINTS_PATCH],
                restored / "points",
            ],
            work,
        )
        for name, component in raw_names(body["target"]).items():
            shutil.copyfile(patch[component], restored / name)
        start = perf_counter()
        verify(inventory(restored), body["target"], "restored target")
        publish(restored, args.output)
        print(f"Restored target verified: {perf_counter() - start:.2f} s")
        total = print_identities("Restored", body["target"])
        print(f"Restored {len(body['target']):,} files, {total:,} bytes")


def main() -> None:
    parser = argparse.ArgumentParser(
        description=__doc__, epilog="Input files must remain unchanged."
    )
    commands = parser.add_subparsers(dest="command", required=True)
    for mode in ("encode", "decode"):
        sub = commands.add_parser(mode)
        sub.add_argument("base", type=Path)
        sub.add_argument("target" if mode == "encode" else "patch", type=Path)
        sub.add_argument("output", type=Path)
        sub.add_argument(
            "--binary", type=Path, default=DEFAULT_BINARY, help="Rust topology example"
        )
        sub.add_argument(
            "--scratch-dir", type=Path, help="disk-backed TMPDIR (defaults to output parent)"
        )
        if mode == "encode":
            sub.add_argument("--workers", type=int, default=1)
    args = parser.parse_args()
    start = perf_counter()
    try:
        binary = args.binary.absolute()
        if not binary.is_file() or not os.access(binary, os.X_OK):
            raise ValueError(f"topology example is not executable: {binary}")
        args.binary = binary
        args.output = args.output.absolute()
        scratch = (args.scratch_dir or args.output.parent).absolute()
        if args.command == "encode":
            if args.workers != -1 and args.workers < 1:
                raise ValueError("--workers must be positive or -1")
            encode(args, scratch)
        else:
            decode(args, scratch)
        peak = max(
            resource.getrusage(kind).ru_maxrss
            for kind in (resource.RUSAGE_SELF, resource.RUSAGE_CHILDREN)
        )
        print(f"Elapsed: {perf_counter() - start:.2f} s; peak process RSS: {peak / 1024:,.1f} MiB")
    except (OSError, TypeError, ValueError, subprocess.CalledProcessError) as exc:
        parser.exit(1, f"{parser.prog}: {exc}\n")


if __name__ == "__main__":
    main()
