#!/usr/bin/env python3
"""Measure concurrent public S3 range throughput beside the pinned medium prefixes."""

import argparse
from concurrent.futures import ThreadPoolExecutor
import hashlib
import json
from pathlib import Path
import subprocess
import time
import zlib

from scale import BUFF, ROOT, file_info, output_json


PART_BYTES = 16 << 20
PARTS_PER_SOURCE = 4
TRANSIENT_HTTP = {"000", "206", "408", "429", "500", "502", "503", "504"}


def fetch(work, role, spec, start):
    end = start + PART_BYTES - 1
    partial = work / f"{role}-{start:012d}.part"
    expected_range = f'bytes {start}-{end}/{spec["archive_bytes"]}'
    begin = time.monotonic()
    for attempt in range(1, 3):
        curl = subprocess.run([
            "curl", "-sSL", "--connect-timeout", "15", "--max-time", "95",
            "--range", f"{start}-{end}", "--header", f'If-Match: {spec["etag"]}',
            "--output", partial, "--write-out", "%{http_code}\n%{header_json}", spec["url"],
        ], capture_output=True, text=True)
        status, _, raw_headers = curl.stdout.partition("\n")
        headers = json.loads(raw_headers or "{}")
        length = partial.stat().st_size if partial.exists() else 0
        if status == "206" and (
            headers.get("content-range") != [expected_range] or headers.get("etag") != [spec["etag"]]
        ):
            raise ValueError(f"{role}/{start}: unexpected Content-Range or ETag")
        if curl.returncode == 0 and status == "206" and length == PART_BYTES:
            complete = partial.rename(partial.with_suffix(".range"))
            return {
                "role": role, "start": start, "end": end, "status": 206, **file_info(complete),
                "attempts": attempt, "elapsed_s": round(time.monotonic() - begin, 3),
            }
        if status not in TRANSIENT_HTTP:
            raise RuntimeError(f"{role}/{start}: HTTP {status}: {curl.stderr}")
    return {
        "role": role, "start": start, "end": end, "status": int(status), "curl_exit": curl.returncode,
        "incomplete_bytes": length, "attempts": attempt, "elapsed_s": round(time.monotonic() - begin, 3),
    }


def contiguous_extent(prefix, spec, parts, work):
    if file_info(prefix) != spec["identity"]:
        raise ValueError(f"{prefix}: pinned prefix mismatch")
    paths = [prefix]
    end = spec["identity"]["bytes"]
    for row in sorted(parts, key=lambda row: row["start"]):
        if row["start"] != end or "sha256" not in row:
            break
        path = work / f'{row["role"]}-{end:012d}.range'
        if file_info(path) != {key: row[key] for key in ("bytes", "sha256")}:
            raise ValueError(f"{path}: verified range changed")
        paths.append(path)
        end = row["end"] + 1
    digest = hashlib.sha256()
    inflater = zlib.decompressobj(31)
    decoded_bytes = 0
    for path in paths:
        with path.open("rb") as source:
            while block := source.read(BUFF):
                digest.update(block)
                decoded_bytes += len(inflater.decompress(block))
    return {"bytes": end, "sha256": digest.hexdigest(), "decoded_tar_bytes": decoded_bytes}


def main():
    args = argparse.ArgumentParser(description=__doc__)
    args.add_argument("scale_dir", type=Path, help="external scale directory containing the two prefixes")
    args.add_argument("probe_dir", type=Path, help="new external directory for the probe ranges and report")
    options = args.parse_args()
    metadata = json.loads((ROOT / "research/datasets/scale.json").read_text())
    variants = metadata["datasets"]["drivaer_medium_prefix"]
    options.probe_dir.mkdir()
    jobs = [
        (options.probe_dir, role, spec, spec["identity"]["bytes"] + index * PART_BYTES)
        for role, spec in variants.items() for index in range(PARTS_PER_SOURCE)
    ]
    start = time.monotonic()
    with ThreadPoolExecutor(max_workers=len(jobs)) as workers:
        tasks = [workers.submit(fetch, *job) for job in jobs]
        results = [task.result() for task in tasks]
    wall = time.monotonic() - start
    verified = sum(row.get("bytes", 0) for row in results)
    extents = {
        role: contiguous_extent(options.scale_dir / spec["filename"], spec, [
            row for row in results if row["role"] == role
        ], options.probe_dir)
        for role, spec in variants.items()
    }
    report = {
        "concurrency": len(jobs), "part_bytes": PART_BYTES, "wall_s": round(wall, 3),
        "verified_bytes": verified, "verified_mib_per_s": round(verified / wall / (1 << 20), 3),
        "ranges": results, "contiguous_compressed_prefixes": extents,
    }
    output_json(options.probe_dir / "probe.json", report)
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
