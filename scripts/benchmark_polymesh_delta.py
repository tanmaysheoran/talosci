#!/usr/bin/env python3
"""Benchmark an experimental lossless delta for binary OpenFOAM points files.

Encode predicts each target coordinate from its nearest base point, in original target order.
Decode needs only the base and the patch; it does not run a spatial search. Input coordinates
for nearest-neighbor encoding must be finite. This format is for experiments, not archival use.
"""

from __future__ import annotations

import argparse
import hashlib
import os
import resource
import struct
import tempfile
from contextlib import contextmanager
from dataclasses import dataclass
from pathlib import Path
from time import perf_counter

import numpy as np
import pyarrow as pa
from polymesh_points import open_points

MAGICS = {
    "nearest": b"PMNEAR01",
    "same-index": b"PMINDX01",
    "plain": b"PMPLAIN1",
    "shuffled": b"PMSHUF01",
}
# Magic, target size, coordinate count, prefix size, block points, target SHA-256.
# A base-dependent mode adds the base size and SHA-256. The suffix size follows from
# the other fields. Each frame has a compressed length; decoded lengths are implicit.
HEADER = struct.Struct("<8sQQQI32s")
IDENTITY = struct.Struct("<Q32s")
FRAME = struct.Struct("<I")
POINT_BYTES = 24
MAX_BLOCK_POINTS = 1_000_000
ZSTD_LEVEL = 3


@dataclass
class Sizes:
    mapping: int = 0
    coordinates: int = 0
    metadata: int = 0
    framing: int = 0
    seconds: float = 0.0

    @property
    def total(self) -> int:
        return self.mapping + self.coordinates + self.metadata + self.framing


class HashedOutput:
    """Count and hash bytes, and optionally write them to a file."""

    def __init__(self, stream):
        self.stream = stream
        self.digest = hashlib.sha256()
        self.size = 0

    def write(self, data):
        self.digest.update(data)
        self.size += len(data)
        if self.stream is not None:
            self.stream.write(data)

    def identity(self) -> tuple[int, bytes]:
        return self.size, self.digest.digest()


def file_identity(path: Path) -> tuple[int, bytes]:
    with path.open("rb") as f:
        return os.fstat(f.fileno()).st_size, hashlib.file_digest(f, "sha256").digest()


def read_exact(stream, size: int) -> bytes:
    data = stream.read(size)
    if len(data) != size:
        raise ValueError("unexpected end of file")
    return data


def coordinate_bits(points: np.memmap) -> np.ndarray:
    return np.asarray(points).view("<u8")


def shuffle(data: np.ndarray, width: int) -> np.ndarray:
    """Transpose byte lanes: one lane per byte of each axis (or base label)."""
    return np.ascontiguousarray(data.view("u1").reshape(-1, width).T)


def unshuffle(data, width: int) -> np.ndarray:
    return np.ascontiguousarray(np.frombuffer(data, dtype="u1").reshape(width, -1).T)


def label_deltas(labels: np.ndarray) -> np.ndarray:
    deltas = labels.astype("<u4")
    # The first label is absolute, and subsequent subtraction wraps modulo 2**32.
    np.subtract(deltas[1:], deltas[:-1], out=deltas[1:])
    return deltas


def encode(
    base_path: Path | None,
    target_path: Path,
    stream,
    *,
    mode: str = "nearest",
    block_points: int = 262_144,
    workers: int = 1,
    target_id: tuple[int, bytes] | None = None,
    base_id: tuple[int, bytes] | None = None,
    progress: bool = False,
) -> Sizes:
    """Encode one format. With no stream, measure the full serialization without retaining it."""
    start_time = perf_counter()
    if not 1 <= block_points <= MAX_BLOCK_POINTS:
        raise ValueError(f"block size must be 1–{MAX_BLOCK_POINTS:,} points")
    if workers != -1 and workers < 1:
        raise ValueError("query workers must be positive or -1 (all CPUs)")
    if mode not in MAGICS or (mode in ("nearest", "same-index")) != (base_path is not None):
        raise ValueError("base file is required for nearest and same-index modes only")
    target = open_points(target_path)
    target_size, target_digest = target_id or file_identity(target_path)
    base = open_points(base_path) if base_path is not None else None
    tree = None
    if mode == "nearest" and base is not None and len(base):
        if len(base) > 2**32:
            raise ValueError("nearest predictor requires at most 2**32 base points")
        from scipy.spatial import cKDTree

        tree_start = perf_counter()
        tree = cKDTree(base, leafsize=32)
        if progress:
            print(
                f"Tree: {perf_counter() - tree_start:.2f} s; "
                f"shares base mmap: {np.shares_memory(tree.data, base)}",
                flush=True,
            )
    output = HashedOutput(stream)
    output.write(
        HEADER.pack(
            MAGICS[mode], target_size, len(target), target.offset, block_points, target_digest
        )
    )
    if base_path is not None:
        output.write(IDENTITY.pack(*(base_id or file_identity(base_path))))
    sizes = Sizes(framing=output.size)
    codec = pa.Codec("zstd", compression_level=ZSTD_LEVEL)

    def write_frame(data) -> int:
        compressed = codec.compress(data)
        output.write(FRAME.pack(len(compressed)))
        sizes.framing += FRAME.size
        output.write(compressed)
        return len(compressed)

    def write_metadata(f, remaining: int):
        while remaining:
            size = min(remaining, POINT_BYTES * block_points)
            sizes.metadata += write_frame(read_exact(f, size))
            remaining -= size

    bits = coordinate_bits(target)
    base_bits = coordinate_bits(base) if base is not None else None
    next_progress = 10
    with target_path.open("rb") as f:
        write_metadata(f, target.offset)
        for start in range(0, len(target), block_points):
            end = min(start + block_points, len(target))
            coords = bits[start:end]
            if tree is not None:
                _, labels = tree.query(target[start:end], workers=workers)
                if np.any(labels >= len(base)):
                    raise ValueError("no finite nearest point (coordinate distance overflow)")
                sizes.mapping += write_frame(shuffle(label_deltas(labels), 4))
                coords = np.bitwise_xor(coords, base_bits[labels]).astype("<u8", copy=False)
            elif mode == "same-index":
                # Target points beyond the base length have an implicit all-zero predictor.
                overlap = min(end, len(base)) - start
                if overlap > 0:
                    coords = coords.copy()
                    coords[:overlap] ^= base_bits[start : start + overlap]
            data = coords if mode == "plain" else shuffle(coords, POINT_BYTES)
            sizes.coordinates += write_frame(data)
            if progress and end * 100 >= next_progress * len(target):
                print(f"  {end:,}/{len(target):,} target points encoded", flush=True)
                next_progress = end * 100 // len(target) + 10
        payload_end = target.offset + POINT_BYTES * len(target)
        f.seek(payload_end)
        write_metadata(f, target_size - payload_end)
    checksum = output.digest.digest()
    if stream is not None:
        stream.write(checksum)
    sizes.framing += len(checksum)
    sizes.seconds = perf_counter() - start_time
    return sizes


def decode(base_path: Path, patch, destination) -> tuple[int, bytes]:
    """Decode a nearest patch to a stream, checking base, patch and target identities."""
    patch_digest = hashlib.sha256()

    def read(size: int) -> bytes:
        data = read_exact(patch, size)
        patch_digest.update(data)
        return data

    magic, size, count, prefix, block_points, digest = HEADER.unpack(read(HEADER.size))
    suffix = size - prefix - POINT_BYTES * count
    if magic != MAGICS["nearest"] or suffix < 0 or not 1 <= block_points <= MAX_BLOCK_POINTS:
        raise ValueError("invalid nearest-point patch header")
    if IDENTITY.unpack(read(IDENTITY.size)) != file_identity(base_path):
        raise ValueError("base file identity does not match patch")
    base_bits = coordinate_bits(open_points(base_path))
    codec = pa.Codec("zstd", compression_level=ZSTD_LEVEL)
    output = HashedOutput(destination)

    def read_frame(raw_size: int):
        (compressed_size,) = FRAME.unpack(read(FRAME.size))
        if not 0 < compressed_size <= raw_size + raw_size // 128 + 1024:
            raise ValueError("invalid compressed frame length")
        data = codec.decompress(read(compressed_size), raw_size)
        if len(data) != raw_size:
            raise ValueError("invalid decompressed frame length")
        return data

    def read_metadata(remaining: int):
        while remaining:
            chunk = min(remaining, POINT_BYTES * block_points)
            output.write(read_frame(chunk))
            remaining -= chunk

    read_metadata(prefix)
    for start in range(0, count, block_points):
        rows = min(block_points, count - start)
        if len(base_bits):
            deltas = unshuffle(read_frame(rows * 4), 4).view("<u4").ravel()
            labels = np.cumsum(deltas, dtype=np.uint32)
            if labels.max() >= len(base_bits):
                raise ValueError("base label outside point array")
        coords = unshuffle(read_frame(rows * POINT_BYTES), POINT_BYTES).view("<u8")
        if len(base_bits):
            coords ^= base_bits[labels]
        output.write(coords.view("u1").reshape(-1))
    read_metadata(suffix)
    if read_exact(patch, patch_digest.digest_size) != patch_digest.digest() or patch.read(1):
        raise ValueError("patch checksum mismatch or trailing data")
    if output.identity() != (size, digest):
        raise ValueError("decoded target identity does not match patch")
    return output.identity()


@contextmanager
def new_output(path: Path):
    """Publish output only if encoding or verified decoding completed, without overwriting."""
    if path.exists():
        raise FileExistsError(path)
    with tempfile.TemporaryDirectory(dir=path.parent) as directory:
        temporary = Path(directory) / "output"
        with temporary.open("wb") as stream:
            yield stream
        os.link(temporary, path)


def benchmark(args):
    start_time = perf_counter()
    base_id = file_identity(args.base)
    target_id = file_identity(args.target)
    print(f"Base:   {len(open_points(args.base)):,} points, {base_id[0]:,} bytes", flush=True)
    print(f"Target: {len(open_points(args.target)):,} points, {target_id[0]:,} bytes", flush=True)
    print(f"Base SHA-256:   {base_id[1].hex()}", flush=True)
    print(f"Target SHA-256: {target_id[1].hex()}", flush=True)
    print(
        f"Zstd {ZSTD_LEVEL}; {args.block_points:,} points/block; {args.workers} query workers; "
        f"input identity scan: {perf_counter() - start_time:.2f} s",
        flush=True,
    )
    with tempfile.TemporaryDirectory(dir=args.temp_dir) as directory:
        patch = Path(directory) / "nearest.patch"
        with patch.open("wb") as stream:
            nearest = encode(
                args.base,
                args.target,
                stream,
                block_points=args.block_points,
                workers=args.workers,
                target_id=target_id,
                base_id=base_id,
                progress=True,
            )
        if patch.stat().st_size != nearest.total:
            raise RuntimeError("patch size accounting mismatch")
        decode_start = perf_counter()
        with patch.open("rb") as stream:
            decoded = decode(args.base, stream, None)
        if decoded != target_id:
            raise RuntimeError("decoded file differs from the original target")
        decode_seconds = perf_counter() - decode_start
    print(
        f"Decoded {decoded[0]:,} bytes; SHA-256 {decoded[1].hex()} matches target "
        f"({decode_seconds:.2f} s, includes base verification)",
        flush=True,
    )

    results = {}
    for mode in ("plain", "shuffled", "same-index"):
        results[mode] = encode(
            args.base if mode == "same-index" else None,
            args.target,
            None,
            mode=mode,
            block_points=args.block_points,
            target_id=target_id,
            base_id=base_id,
        )
    results["nearest"] = nearest
    print("All sizes in bytes; metadata is compressed target prefix/suffix.")
    print(
        f"{'Mode':<12} {'Total':>15} {'Mapping':>13} {'Coordinates':>15} "
        f"{'Metadata':>10} {'Framing':>10} {'Encode s':>10}"
    )
    for mode, sizes in results.items():
        print(
            f"{mode:<12} {sizes.total:15,} {sizes.mapping:13,} {sizes.coordinates:15,} "
            f"{sizes.metadata:10,} {sizes.framing:10,} {sizes.seconds:10.2f}"
        )
    points = len(open_points(args.target))
    print(
        f"Raw: {points * POINT_BYTES:,} coordinate bytes, "
        f"{target_id[0] - points * POINT_BYTES:,} header/trailer bytes, "
        f"{points * 4 if len(open_points(args.base)) else 0:,} nearest mapping bytes"
    )
    for mode, size in [("raw", target_id[0])] + [
        (mode, results[mode].total) for mode in ("plain", "shuffled", "same-index")
    ]:
        saved = size - nearest.total
        print(f"Nearest savings vs {mode}: {saved:+,} bytes ({saved / size:+.2%})")
    print(f"Elapsed: {perf_counter() - start_time:.2f} s")
    # The benchmark environment is Linux, where ru_maxrss is in KiB.
    print(f"Peak process RSS: {resource.getrusage(resource.RUSAGE_SELF).ru_maxrss / 1024:,.1f} MiB")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    commands = parser.add_subparsers(dest="command", required=True)
    for command, help_text in (
        ("benchmark", "encode, verify and compare against three Zstd controls"),
        ("encode", "write a nearest-point delta patch"),
        ("decode", "reconstruct a target file and check all identities"),
    ):
        sub = commands.add_parser(command, help=help_text)
        sub.add_argument("base", type=Path, help="original OpenFOAM points file")
        if command in ("encode", "benchmark"):
            sub.add_argument("target", type=Path, help="target OpenFOAM points file")
            sub.add_argument(
                "--block-points",
                type=int,
                default=262_144,
                help="points/frame (default: %(default)s)",
            )
            sub.add_argument(
                "--workers",
                type=int,
                default=1,
                help="cKDTree query workers (default: %(default)s)",
            )
        if command == "benchmark":
            sub.add_argument("--temp-dir", type=Path, help="scratch directory for temporary patch")
        else:
            sub.add_argument("patch", type=Path, help="nearest-point delta patch")
        if command == "decode":
            sub.add_argument("output", type=Path, help="path for reconstructed points file")
    args = parser.parse_args()
    try:
        if args.command == "benchmark":
            benchmark(args)
        elif args.command == "encode":
            with new_output(args.patch) as stream:
                sizes = encode(
                    args.base,
                    args.target,
                    stream,
                    block_points=args.block_points,
                    workers=args.workers,
                )
            print(f"Encoded {sizes.total:,} bytes in {sizes.seconds:.2f} s")
        else:
            with args.patch.open("rb") as patch, new_output(args.output) as destination:
                size, digest = decode(args.base, patch, destination)
            print(f"Decoded {size:,} bytes; SHA-256 {digest.hex()}")
    except (OSError, ValueError) as exc:
        parser.exit(1, f"{parser.prog}: {exc}\n")


if __name__ == "__main__":
    main()
