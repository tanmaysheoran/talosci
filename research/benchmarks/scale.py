#!/usr/bin/env python3
"""Verify source identities and benchmark the scale and cross-domain mesh pairs."""

import argparse
from array import array
import hashlib
import json
import os
import platform
from pathlib import Path
import re
import shutil
import struct
import subprocess
import sys
import tarfile
import tempfile
import tomllib
import zipfile

from geometry import ROOT, file_info


TOOLS = ROOT / "target/release/examples"
BUFF = 1 << 20
MEDIUM_ROWS = 1 << 22
RANGE_BYTES = 94 << 20
UGRID_HEADER = struct.Struct(">7I")


def output_json(path, value):
    path.write_text(json.dumps(value, indent=2) + "\n")


def foam_header(count):
    return (
        'FoamFile\n{\n    version 2.0;\n    format binary;\n'
        '    class vectorField;\n    arch "LSB;label=32;scalar=64";\n'
        '    object points;\n}\n'
        f'{count}\n('
    ).encode("ascii")


def medium_points(archive, spec, output):
    with tarfile.open(archive, mode="r|gz") as tar:
        member = next(m for m in tar if m.name == spec["member"])
        if not member.isfile() or member.size != spec["member_bytes"]:
            raise ValueError(f"{archive}: incorrect points member")
        with tar.extractfile(member) as points:
            prefix = points.read(4096)
            match = re.search(rb"\n([1-9][0-9]*)\n\(", prefix)
            if not match or b"format binary;" not in prefix[:match.start()]:
                raise ValueError(f"{archive}: unexpected points header")
            count = int(match[1])
            if count != spec["original_points"] or member.size < match.end() + count * 24 + 1:
                raise ValueError(f"{archive}: unexpected original point count")
            with output.open("wb") as sample:
                sample.write(foam_header(MEDIUM_ROWS))
                data = prefix[match.end():]
                payload = hashlib.sha256()
                left = MEDIUM_ROWS * 24
                while left:
                    if not data:
                        raise EOFError(f"{archive}: incomplete coordinate prefix")
                    sample.write(data)
                    payload.update(data)
                    left -= len(data)
                    data = points.read(min(left, BUFF)) if left else b""
                sample.write(b")\n")
    return {
        "original_payload_offset": match.end(),
        "coordinate_bytes": MEDIUM_ROWS * 24,
        "original_coordinate_prefix_sha256": payload.hexdigest(),
        "benchmarked_points": MEDIUM_ROWS,
        "points_input": file_info(output),
    }


def ugrid_points(archive, spec, output, raw):
    with zipfile.ZipFile(archive) as zipped, zipped.open(spec["member"]) as member:
        with raw.open("wb") as dest:
            shutil.copyfileobj(member, dest, BUFF)
    with raw.open("rb") as source, output.open("wb") as points:
        counts = UGRID_HEADER.unpack(source.read(UGRID_HEADER.size))
        count, tris, quads, tets, pyramids, prisms, hexes = counts
        if count != spec["original_points"] or (tris, tets, pyramids, prisms) != (0, 0, 0, 0):
            raise ValueError(f"{archive}: expected the hexahedral variant")
        payload_bytes = 24 * count
        length = UGRID_HEADER.size + payload_bytes + 4 * (5 * quads + 8 * hexes)
        if length != raw.stat().st_size:
            raise ValueError(f"{archive}: inconsistent UGRID length")
        points.write(foam_header(count))
        left = payload_bytes
        payload = hashlib.sha256()
        while left:
            data = source.read(min(left, BUFF))
            payload.update(data)
            lane = array("Q", data)
            lane.byteswap()
            points.write(lane.tobytes())
            left -= len(data)
        points.write(b")\n")
    # Verify the conversion separately by reversing each serialized word.
    reversed_payload = hashlib.sha256()
    with output.open("rb") as points:
        points.seek(len(foam_header(count)))
        left = payload_bytes
        while left:
            data = points.read(min(left, BUFF))
            reversed_payload.update(b"".join(data[i:i+8][::-1] for i in range(0, len(data), 8)))
            left -= len(data)
    if reversed_payload.digest() != payload.digest():
        raise ValueError(f"{archive}: derived coordinate bytes do not reverse to the input")
    return {
        "benchmarked_points": count,
        "coordinate_bytes": payload_bytes,
        "original_coordinate_sha256": payload.hexdigest(),
        "boundary_quads": quads,
        "volume_hexes": hexes,
        "ugrid_input": file_info(raw),
        "points_input": file_info(output),
    }


def acquire(spec, path):
    if path.exists():
        return
    with tempfile.TemporaryDirectory(dir=path.parent) as tmp:
        download = Path(tmp) / "artifact"
        command = ["curl", "-fsSL", "--max-time", "600", "-o", download]
        if "archive_bytes" in spec:
            command += [
                "--range", f"0-{RANGE_BYTES - 1}", "--header", f'If-Match: {spec["etag"]}',
                "--dump-header", Path(tmp) / "headers",
            ]
        subprocess.run([*command, spec["url"]], check=True)
        if "archive_bytes" in spec:
            headers = (Path(tmp) / "headers").read_text().lower()
            expected_range = f'content-range: bytes 0-{RANGE_BYTES - 1}/{spec["archive_bytes"]}'
            if expected_range not in headers or f'etag: {spec["etag"]}' not in headers:
                raise ValueError(f"{path}: wrong HTTP range or ETag")
        if file_info(download) != spec["identity"]:
            raise ValueError(f"{path}: downloaded size or SHA-256 differs")
        download.rename(path)


def prepare(work, datasets, scratch):
    observations = {}
    pairs = {}
    for case, variants in datasets.items():
        observations[case] = {}
        for role, spec in variants.items():
            artifact = work / spec["filename"]
            acquire(spec, artifact)
            identity = file_info(artifact)
            if spec["identity"] != identity:
                raise ValueError(f"{artifact}: wrong size or SHA-256")
            prefix = scratch / f"{case}-{role}"
            points = prefix.with_suffix(".points")
            raw = prefix.with_suffix(".ugrid")
            if case == "drivaer_medium_prefix":
                if identity["bytes"] != RANGE_BYTES:
                    raise ValueError(f"{artifact}: unexpected compressed prefix length")
                observed = medium_points(artifact, spec, points)
            else:
                observed = ugrid_points(artifact, spec, points, raw)
                pairs.setdefault("tmr_bump_ugrid_raw", {})[role] = raw
            observations[case][role] = {"identity": identity, **observed}
            if "observed" in spec and spec["observed"] != observed:
                raise ValueError(f"{case}/{role}: extracted identity differs")
            pairs.setdefault(case, {})[role] = points
    return observations, pairs


def verified(original, restored):
    expected, actual = file_info(original), file_info(restored)
    if expected != actual:
        raise ValueError(f"{restored}: independent SHA-256 or length mismatch")
    return actual


def cas_file(root, digest, extension):
    return root / digest[:2] / digest[2:4] / f"{digest}.{extension}"


def benchmark(pair, scratch, native, time_bin):
    pairs = {role: file_info(path) for role, path in pair.items()}
    base, target = pair["base"], pair["target"]
    output = scratch / "restored"
    log = scratch / "rss"
    env = os.environ | {"RAYON_NUM_THREADS": "2", "TMPDIR": str(scratch)}
    peak_rss = {}

    def run(label, *command):
        full = [time_bin, "-f", "%M", "-o", log, "--", *command] if time_bin else command
        stdout = subprocess.check_output(full, env=env, text=True)
        if time_bin:
            peak_rss[label] = int(log.read_text())
        return stdout.strip()

    zstd = {}
    for role, path in pair.items():
        frame = scratch / "snapshot.zst"
        run(f"zstd_encode_{role}", "zstd", "-q", "-T1", "-3", path, "-o", frame)
        run(f"zstd_decode_{role}", "zstd", "-qd", frame, "-o", output)
        zstd[role] = {"frame": file_info(frame), "restored": verified(path, output)}
        frame.unlink()
        output.unlink()

    store = scratch / "cas"
    cdc = TOOLS / "study_cdc"
    base_chunks = set()
    fastcdc = {}
    for role, path in pair.items():
        layout_id = run(f"cdc_encode_{role}", cdc, "cdc-encode", path, store)
        layout = cas_file(store / "objects", layout_id, "json")
        hashes = {item["hash"] for item in json.loads(layout.read_text())["chunks"]}
        sizes = {key: cas_file(store / "chunks", key, "chk").stat().st_size for key in hashes}
        run(f"cdc_decode_{role}", cdc, "cdc-decode", store, layout_id, output)
        fastcdc[role] = {
            "layout_blake3": layout_id,
            "layout_bytes": layout.stat().st_size,
            "unique_chunks": len(hashes),
            "standalone_framed_bytes": sum(sizes.values()),
            "new_framed_bytes": sum(size for key, size in sizes.items() if key not in base_chunks),
            "reused_unique_chunks": len(hashes.intersection(base_chunks)),
            "restored": verified(path, output),
        }
        base_chunks.update(hashes)
        output.unlink()

    results = {"inputs": pairs, "zstd3": zstd, "fastcdc": fastcdc}
    if native:
        shuffle = {}
        frame = scratch / "shuffle.zst"
        for role, path in pair.items():
            run(f"shuffle_encode_{role}", cdc, "shuffle-encode", path, frame)
            run(f"shuffle_decode_{role}", cdc, "shuffle-decode", frame, output)
            shuffle[role] = {"frame": file_info(frame), "restored": verified(path, output)}
            frame.unlink()
            output.unlink()
        results["standalone_byte_shuffle_zstd3"] = shuffle
        xor = scratch / "same-label.delta"
        run("xor_encode", cdc, "xor-encode", base, target, xor)
        run("xor_decode", cdc, "xor-decode", base, xor, output)
        results["same_label_xor_byte_shuffle_zstd3"] = {
            "patch": file_info(xor),
            "restored": verified(target, output),
        }
        xor.unlink()
        output.unlink()
        points = TOOLS / "polymesh_points"
        patch, pairing = scratch / "points.delta", scratch / "pairing.u32"
        run("points_encode", points, "encode", base, target, patch, pairing, scratch)
        run("points_decode", points, "decode", base, patch, output)
        with pairing.open("rb") as raw_pairing:
            labels = array("I")
            labels.fromfile(raw_pairing, pairing.stat().st_size // 4)
        if sys.byteorder != "little":
            labels.byteswap()
        results["native_points"] = {
            "patch": file_info(patch),
            "reciprocal_pairs": len(labels) - labels.count(0xFFFFFFFF),
            "pairing_intermediate": file_info(pairing),
            "restored": verified(target, output),
        }
    results["peak_rss_kib_by_invocation"] = peak_rss
    return results


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("work", type=Path, help="external corpus scale directory")
    parser.add_argument("--datasets", type=Path, default=ROOT / "research/datasets/scale.json")
    parser.add_argument("--output", type=Path, default=ROOT / "research/results/scale.json")
    parser.add_argument("--time-bin", type=Path, help="optional GNU time binary for peak RSS")
    args = parser.parse_args()
    metadata = json.loads(args.datasets.read_text())
    work = args.work.resolve()
    work.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=work) as tmp:
        scratch = Path(tmp)
        observed, pairs = prepare(work, metadata["datasets"], scratch)
        results = {}
        for case, pair in pairs.items():
            with tempfile.TemporaryDirectory(dir=scratch) as run_dir:
                results[case] = benchmark(
                    pair, Path(run_dir), case != "tmr_bump_ugrid_raw", args.time_bin
                )
            print(f"Verified {case}", flush=True)
    deps = tomllib.loads((ROOT / "Cargo.lock").read_text())["package"]
    config = {
        "git_head": subprocess.check_output(["git", "rev-parse", "HEAD"], text=True).strip(),
        "python": platform.python_version(),
        "rustc": subprocess.check_output(["rustc", "--version"], text=True).strip(),
        "zstd_cli": subprocess.check_output(["zstd", "--version"], text=True).strip(),
        "curl": subprocess.check_output(["curl", "--version"], text=True).splitlines()[0],
        "cargo_lock_versions": {
            dep["name"]: dep["version"] for dep in deps
            if dep["name"] in {"blake3", "fastcdc", "rayon", "zstd", "zstd-sys"}
        },
        "release_binaries": {name: file_info(TOOLS / name) for name in ("polymesh_points", "study_cdc")},
        "rayon_threads": 2,
        "zstd_cli_threads": 1,
        "native_format": "TLSPNT01, 262144 point blocks, Zstd level 3",
        "standalone_shuffle_format": "TLSBSH01, 24 byte lanes per 262144 point block, Zstd level 3",
        "same_label_xor_format": "TLSXOR01; XOR with same-label base XYZ bits, or zero beyond base end; then the same byte shuffle and Zstd-3",
        "fastcdc": "v2020, 256 KiB / 1 MiB / 4 MiB, single chunk <= 64 KiB, FsChunkStore Zstd-3/raw frames",
        "trials_per_method_and_target": 1,
        "verification": "independent Python hashlib SHA-256 and exact file length after actual decode",
    }
    output_json(args.output, {"config": config, "observed_inputs": observed, "results": results})


if __name__ == "__main__":
    main()
