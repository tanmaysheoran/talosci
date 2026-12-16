#!/usr/bin/env python3
"""Download and verify the mesh sample corpus listed in corpus/manifest.json.

Files are written to --dir, $TALOS_CORPUS_DIR, or ../talosci-corpus next to the repository.
The first fetch of a file records its size and SHA-256 in the manifest; later runs check
existing files against those values and download only what is missing.
"""

from __future__ import annotations

import argparse
import hashlib
import http.client
import json
import os
import sys
import time
import urllib.error
import urllib.request
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
MANIFEST = REPO / "corpus" / "manifest.json"
CHUNK = 1 << 20
ATTEMPTS = 4


def digest(path: Path, algo: str) -> str:
    h = hashlib.new(algo)
    with path.open("rb") as f:
        while block := f.read(CHUNK):
            h.update(block)
    return h.hexdigest()


def download(url: str, dest: Path) -> None:
    """Fetch url into dest, resuming a partial download after a dropped connection."""
    part = dest.with_name(dest.name + ".part")
    dest.parent.mkdir(parents=True, exist_ok=True)
    for attempt in range(1, ATTEMPTS + 1):
        have = part.stat().st_size if part.exists() else 0
        headers = {"User-Agent": "talosci-fetch-corpus"}
        if have:
            headers["Range"] = f"bytes={have}-"
        try:
            with urllib.request.urlopen(
                urllib.request.Request(url, headers=headers), timeout=60
            ) as r:
                start = have if r.status == 206 else 0
                length = r.headers.get("Content-Length")
                with part.open("ab" if start else "wb") as out:
                    while block := r.read(CHUNK):
                        out.write(block)
            # A dropped connection can end the read loop early without raising.
            if length is None or part.stat().st_size == start + int(length):
                part.replace(dest)
                return
        except urllib.error.HTTPError as e:
            if e.code == 416 and have:
                part.unlink()
            elif e.code < 500:
                raise
        except (urllib.error.URLError, http.client.HTTPException, TimeoutError, ConnectionError):
            pass
        if attempt < ATTEMPTS:
            time.sleep(2 * attempt)
    raise RuntimeError(f"gave up after {ATTEMPTS} attempts: {url}")


def process(entry: dict, root: Path, check_only: bool) -> str:
    """Return 'ok', 'fetched', 'missing' or 'MISMATCH' and fill in size and SHA-256 if unset."""
    dest = root / entry["path"]
    fetched = False
    if not dest.exists():
        if check_only:
            return "missing"
        download(entry["url"], dest)
        fetched = True
        if upstream := entry.get("upstream"):
            algo, want = upstream.split(":", 1)
            if digest(dest, algo) != want:
                dest.rename(dest.with_name(dest.name + ".bad"))
                return "MISMATCH"
    size, sha = dest.stat().st_size, digest(dest, "sha256")
    if entry.get("sha256") is None:
        entry["bytes"], entry["sha256"] = size, sha
    elif (entry["bytes"], entry["sha256"]) != (size, sha):
        return "MISMATCH"
    return "fetched" if fetched else "ok"


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--dir", type=Path, help="corpus directory")
    parser.add_argument("--set", action="append", help="only this set (repeatable)")
    parser.add_argument("--check", action="store_true", help="verify existing files only")
    parser.add_argument("--list", action="store_true", help="list entries and exit")
    args = parser.parse_args()

    manifest = json.loads(MANIFEST.read_text(encoding="utf-8"))
    unknown = set(args.set or []) - set(manifest["sets"])
    if unknown:
        parser.error(f"unknown set: {', '.join(sorted(unknown))}")
    entries = [e for e in manifest["entries"] if not args.set or e["set"] in args.set]
    if args.list:
        for e in entries:
            size = f"{e['bytes'] / 2**20:9.1f} MiB" if e.get("bytes") else "        ? MiB"
            print(f"{size}  {e['set']:<26} {e['path']}")
        return 0

    default_root = os.environ.get("TALOS_CORPUS_DIR", REPO.parent / "talosci-corpus")
    root = Path(args.dir or default_root).expanduser().resolve()
    print(f"corpus directory: {root}")
    failed = 0
    for e in entries:
        before = e.get("sha256")
        try:
            status = process(e, root, args.check)
        except (OSError, RuntimeError) as err:
            status = f"FAILED ({err})"
        if e.get("sha256") != before:
            MANIFEST.write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
        failed += status not in ("ok", "fetched")
        print(f"{status:<9} {e['path']}", flush=True)
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
