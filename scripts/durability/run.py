#!/usr/bin/env python3
from __future__ import annotations

import argparse
import json
import os
import sys
import time
import uuid
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import images
from build_guest import digest
from cases import CASES, FILESYSTEMS, expected_cases, shard_of
from controls import Controls
from machine import GuestFailure, Machine, accelerator, qemu_version
from qualify import Qualification, require_tools

ROOT = Path(__file__).resolve().parents[2]


def run_id() -> str:
    run = os.environ.get("GITHUB_RUN_ID")
    return f"{run}-{os.environ.get('GITHUB_RUN_ATTEMPT', '1')}" if run else f"local-{uuid.uuid4()}"


def shard(value: str) -> tuple[int, int]:
    index, _, total = value.partition("/")
    try:
        parsed = int(index), int(total)
    except ValueError as exc:
        raise argparse.ArgumentTypeError("use INDEX/TOTAL, for example 0/2") from exc
    if not 0 <= parsed[0] < parsed[1]:
        raise argparse.ArgumentTypeError("the shard index must be below the total")
    return parsed


def arguments() -> argparse.Namespace:
    parser = argparse.ArgumentParser(description="Run whole-guest crash qualification.")
    parser.add_argument("--filesystem", choices=FILESYSTEMS, required=True)
    chosen = parser.add_mutually_exclusive_group(required=True)
    chosen.add_argument("--case", action="append", choices=sorted(CASES), help="diagnostic subset")
    chosen.add_argument("--all", action="store_true", help="every case, repetition and control")
    parser.add_argument("--output", type=Path, required=True, help="new evidence directory")
    parser.add_argument("--guest", type=Path, default=ROOT / "target/durability/guest")
    parser.add_argument("--jobs", type=int, default=1, help="virtual machines to run at once")
    parser.add_argument("--shard", type=shard, default=(0, 1), help="INDEX/TOTAL of the case list")
    return parser.parse_args()


def environment(args: argparse.Namespace, guest: dict, identity: str) -> dict:
    return {
        **guest,
        "run_id": run_id(),
        "filesystem": args.filesystem,
        "filesystem_uuid": identity,
        "qemu_version": qemu_version(),
        "accelerator": accelerator(),
        "cache_mode": "none",
        "guest_cpus": 2,
        "guest_memory_mib": 2048,
        "image_bytes": images.SIZE,
        "arguments": sys.argv[1:],
    }


def validate_boot_files(directory: Path, guest: dict) -> None:
    for name, field in (("vmlinuz", "kernel_digest"), ("initramfs.cpio", "initramfs_digest")):
        if digest((directory / name).read_bytes()) != guest.get(field):
            raise GuestFailure(f"{name} does not match the guest manifest's {field}")


def qualify(args: argparse.Namespace) -> bool:
    started = time.monotonic()
    if not (args.guest / "guest.json").is_file():
        raise GuestFailure(f"no guest in {args.guest}; run build_guest.py first")
    guest = json.loads((args.guest / "guest.json").read_text())
    validate_boot_files(args.guest, guest)
    require_tools(args.filesystem)
    args.output.mkdir(parents=True, exist_ok=True)
    if any(args.output.iterdir()):
        raise GuestFailure(f"{args.output} already contains files; use a new directory")
    images.require_direct_io(args.output)
    selected = shard_of(expected_cases(args.filesystem, args.case), *args.shard)
    identity = images.create(args.output / "baseline.img", args.filesystem)
    details = environment(args, guest, identity)
    (args.output / "manifest.json").write_text(json.dumps(
        [{"revision": details["revision"], "filesystem": args.filesystem, "case_id": case,
          "repetition": repetition} for case, repetition in selected], indent=1) + "\n")
    qualification = Qualification(
        Machine(args.guest, args.filesystem, identity), args.output, details
    )
    try:
        qualification.prepare()
        print(f"{args.filesystem}: baseline ready, running {len(selected)} cases", flush=True)
        with ThreadPoolExecutor(args.jobs) as workers:
            records = []
            for record in workers.map(lambda case: qualification.run_case(*case), selected):
                records.append(record)
                detail = "; ".join(record["problems"])[:400]
                print(f"{record['case_id']}-{record['repetition']} {record['result']} {detail}",
                      flush=True)
        passed = all(record["result"] == "passed" for record in records)
        if args.all and args.shard[0] == 0:
            results = Controls(qualification, records).run()
            (args.output / "controls.json").write_text(json.dumps(results, indent=2) + "\n")
            for result in results:
                state = "passed" if result["passed"] else "failed"
                print(f"control {result['name']} {state}: {result['observed']}", flush=True)
            passed = passed and all(result["passed"] for result in results)
    finally:
        qualification.close()
        details["elapsed_seconds"] = round(time.monotonic() - started, 1)
        (args.output / "environment.json").write_text(json.dumps(details, indent=2) + "\n")
    return passed


def main() -> int:
    args = arguments()
    try:
        return int(not qualify(args))
    except (GuestFailure, images.ImageError, OSError) as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())
