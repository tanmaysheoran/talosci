"""Measure byte-exact storage for the pinned vehicle model inputs."""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import platform
import shutil
import subprocess
import tarfile
import tempfile
import urllib.request
import zipfile
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from http.client import HTTPException
from importlib.metadata import version
from pathlib import Path

from talos_ci.vcs import TalosRepository

ROOT = Path(__file__).resolve().parents[2]
DATASET = ROOT / "research/datasets/vehicles.json"
RESULT = ROOT / "research/results/vehicles.json"
CDC_EXAMPLE = ROOT / "target/release/examples/study_cdc"
BODY_ZIP = "STEP/Body/Body_CFD_Devel_4.zip"
BODY_STEP = "STEP/Body/Body_CFD_Devel_4.STEP"


def identity(path: Path) -> dict:
    with path.open("rb") as stream:
        digest = hashlib.file_digest(stream, "sha256").hexdigest()
    return {"bytes": path.stat().st_size, "sha256": digest}


def model_signature(path: Path) -> str:
    size = path.stat().st_size
    with path.open("rb") as stream:
        header = stream.read(256)
        if path.suffix.lower() in {".step", ".stp"} and header.lstrip().startswith(
            b"ISO-10303-21;"
        ):
            stream.seek(max(0, size - 256))
            if stream.read().rstrip().endswith(b"END-ISO-10303-21;"):
                return "ISO-10303-21"
        if path.suffix.lower() in {".sldasm", ".sldprt", ".sldblk"}:
            if header.startswith(bytes.fromhex("d0cf11e0a1b11ae1")):
                return "OLE compound binary"
            if len(header) == 256 and header[4:8] == b"\x00\x00\x00\x04":
                return "SolidWorks binary envelope (observed header)"
        if path.suffix.lower() == ".fbx" and header.startswith(b"Kaydara FBX Binary  \x00\x1a\x00"):
            return f"binary FBX {int.from_bytes(header[23:27], 'little')}"
        if path.suffix.lower() == ".blend" and header.startswith(b"BLENDER"):
            return header[:12].decode("ascii")
        if path.suffix.lower() == ".stl":
            triangles = int.from_bytes(header[80:84], "little")
            if len(header) >= 84 and triangles > 0 and size == 84 + 50 * triangles:
                return f"binary STL, {triangles} triangles"
    raise ValueError(f"unexpected model signature or length: {path}")


def formula_inputs(source: Path, revision: str, group: str, destination: Path) -> list[str]:
    """Copy model members from a pinned Git tree."""
    history = source / "formula-history"
    directories = ["Solidworks", "Drawings"] if group == "solidworks" else ["STEP"]
    extensions = {".sldasm", ".sldprt", ".sldblk"} if group == "solidworks" else {".step", ".stp"}
    names = []
    destination.mkdir()
    command = ["git", "-C", str(history), "archive", revision, *directories]
    with subprocess.Popen(command, stdout=subprocess.PIPE) as process:
        with tarfile.open(fileobj=process.stdout, mode="r|") as tar:
            for member in tar:
                if not member.isfile():
                    continue
                name = Path(member.name)
                if name.is_absolute() or ".." in name.parts:
                    raise ValueError(f"invalid source archive path: {member.name}")
                if not name.parts or name.parts[0] not in directories or name.name.startswith("~$"):
                    continue
                if name.suffix.lower() in extensions:
                    dest = destination / name
                    dest.parent.mkdir(parents=True, exist_ok=True)
                    with tar.extractfile(member) as model, dest.open("xb") as output:
                        shutil.copyfileobj(model, output)
                    names.append(name.as_posix())
                elif name.as_posix() == BODY_ZIP:
                    with tar.extractfile(member) as archive, tempfile.TemporaryFile(dir=source) as payload:
                        shutil.copyfileobj(archive, payload)
                        with zipfile.ZipFile(payload) as body:
                            extracted = destination / BODY_STEP
                            extracted.parent.mkdir(parents=True, exist_ok=True)
                            with body.open(Path(BODY_STEP).name) as model, extracted.open("xb") as out:
                                shutil.copyfileobj(model, out)
                    names.append(BODY_STEP)
        # Drain tar's terminal padding before waiting for the producer.
        while process.stdout.read(1 << 20):
            pass
        if process.wait() != 0:
            raise ValueError(f"cannot read Formula 1000 model at {revision}")
    return sorted(names)


def fetch_model(row: dict, dest: Path) -> None:
    if row["bytes"] < 128 * 1024**2:
        subprocess.run(["curl", "-fL", "--retry", "2", "-o", dest, row["url"]], check=True)
        return

    # The public geometry link issues a short-lived redirect; resolve it per request.
    size = row["bytes"]
    block = 4 * 1024**2
    with dest.open("wb") as output, ThreadPoolExecutor(max_workers=8) as workers:
        output.truncate(size)

        def fetch_range(start: int) -> None:
            end = min(start + block, size) - 1
            request = urllib.request.Request(row["url"], headers={"Range": f"bytes={start}-{end}"})
            for attempt in range(4):
                try:
                    with urllib.request.urlopen(request, timeout=75) as response:
                        if response.status != 206 or (
                            response.headers.get("Content-Range") != f"bytes {start}-{end}/{size}"
                        ):
                            raise ValueError("unexpected public geometry response range")
                        data = response.read(end - start + 2)
                    if len(data) != end - start + 1:
                        raise OSError("short public geometry response")
                    if os.pwrite(output.fileno(), data, start) != len(data):
                        raise OSError("short write to geometry file")
                    return
                except (OSError, HTTPException):
                    if attempt == 3:
                        raise

        for _ in workers.map(fetch_range, range(0, size, block)):
            pass


def prepare(source: Path, snaps: dict, needed: set[str]) -> None:
    verified_git_members = {}
    for key in sorted(needed):
        snap = snaps[key]
        if snap["transport"] == "git":
            destination = source / key
            if not destination.exists():
                with tempfile.TemporaryDirectory(prefix=f"{key}-", dir=source) as temp:
                    staging = Path(temp) / key
                    names = formula_inputs(source, snap["revision"], snap["group"], staging)
                    if names != sorted(row["name"] for row in snap["files"]):
                        raise ValueError(f"Formula 1000 member list mismatch: {key}")
                    verify_workspace(staging, expected_files(snap))
                    for row in snap["files"]:
                        same_content = verified_git_members.get((row["sha256"], row["bytes"]))
                        if same_content is not None:
                            member = staging / row["name"]
                            member.unlink()
                            os.link(same_content, member)
                    staging.rename(destination)
        for row in snap["files"]:
            path = source / row["path"]
            if snap["transport"] == "raw" and not path.exists():
                path.parent.mkdir(parents=True, exist_ok=True)
                partial = path.with_name(path.name + ".part")
                fetch_model(row, partial)
                if identity(partial) != {"bytes": row["bytes"], "sha256": row["sha256"]}:
                    raise ValueError(f"download verification failed: {row['name']}")
                partial.rename(path)
            if (
                identity(path) != {"bytes": row["bytes"], "sha256": row["sha256"]}
                or model_signature(path) != row["signature"]
            ):
                raise ValueError(f"model verification failed: {row['name']}")
            if snap["transport"] == "git":
                verified_git_members.setdefault((row["sha256"], row["bytes"]), path)


def find_workspace_files(root: Path) -> set[str]:
    result = set()
    for parent, dirs, names in os.walk(root):
        if Path(parent) == root and ".talos" in dirs:
            dirs.remove(".talos")
        result.update((Path(parent) / name).relative_to(root).as_posix() for name in names)
    return result


def verify_workspace(root: Path, expected: dict[str, dict]) -> None:
    if find_workspace_files(root) != expected.keys():
        raise ValueError("checkout path set does not match the model snapshot")
    for name, wanted in expected.items():
        if identity(root / name) != wanted:
            raise ValueError(f"checkout byte mismatch: {name}")


def stage(root: Path, source: dict[str, Path]) -> None:
    for name, path in source.items():
        dest = root / name
        dest.parent.mkdir(parents=True, exist_ok=True)
        os.link(path, dest)


def remove_workspace_files(root: Path, names: set[str]) -> None:
    for name in names:
        (root / name).unlink()


def store_contents(store: Path, content_by_path: dict[str, str]) -> tuple[dict, dict, dict]:
    chunks = {}
    frames = Counter()
    for path in (store / "chunks").rglob("*.chk"):
        with path.open("rb") as stream:
            flag = stream.read(1)
        codec = {b"\x00": "raw", b"\x01": "zstd"}[flag]
        chunks[path.stem] = path.stat().st_size
        frames[codec] += chunks[path.stem]
    layouts = {}
    layout_chunks = {}
    for path in (store / "objects").rglob("*.json"):
        obj = json.loads(path.read_text())
        if obj["type"] == "layout":
            if obj["encoding"] != "raw-cdc":
                raise ValueError(f"unexpected Talos encoding: {obj['encoding']}")
            layouts[obj["content_hash"]] = path.stat().st_size
            layout_chunks[obj["content_hash"]] = [ref["hash"] for ref in obj["chunks"]]
    by_path = {name: layout_chunks[content] for name, content in content_by_path.items()}
    return (
        {
            "framed_chunk_count": len(chunks),
            "framed_chunk_bytes": sum(chunks.values()),
            "framed_bytes_by_codec": dict(sorted(frames.items())),
            "layout_count": len(layouts),
            "layout_bytes": sum(layouts.values()),
        },
        chunks,
        by_path,
    )


def ingest(repo: TalosRepository, expected: dict[str, dict], label: str) -> tuple[str, dict]:
    repo.add(["."], force_raw_cdc=True)
    rev = repo.commit(label, author="Storage benchmark <benchmark@example.invalid>")
    entries = repo.snapshot_tree(rev)["entries"]
    paths = {entry["path"] for entry in entries}
    if paths != expected.keys():
        raise ValueError(
            f"committed path mismatch: missing {sorted(expected.keys() - paths)}, "
            f"extra {sorted(paths - expected.keys())}"
        )
    content_by_path = {}
    for entry in entries:
        name = entry["path"]
        artifact = repo.get_artifact(entry["artifact_id"])
        if artifact["size_bytes"] != expected[name]["bytes"]:
            raise ValueError(f"artifact size mismatch: {name}")
        content_by_path[name] = artifact["content_hash"]
    return rev, content_by_path


def zstd_snapshot(root: Path, files: dict[str, Path], expected: dict[str, dict]) -> int:
    total = 0
    frame = root / "independent.zst"
    decoded = root / "independent.decoded"
    for name, path in files.items():
        with frame.open("wb") as stream:
            subprocess.run(["zstd", "-q", "-3", "-T1", "-c", "--", path], stdout=stream, check=True)
        total += frame.stat().st_size
        with decoded.open("wb") as stream:
            subprocess.run(["zstd", "-q", "-d", "-c", "--", frame], stdout=stream, check=True)
        if identity(decoded) != expected[name]:
            raise ValueError(f"Zstd verification failed: {name}")
        decoded.unlink()
    frame.unlink()
    return total


def expected_files(snapshot: dict) -> dict:
    return {
        row["name"]: {"bytes": row["bytes"], "sha256": row["sha256"]} for row in snapshot["files"]
    }


def fresh_cas(
    cdc_bin: Path, store: Path, files: dict[str, Path], expected: dict
) -> tuple[dict, dict, dict]:
    restored = store.parent / "restored"
    content_by_path = {}
    for name, model in files.items():
        layout_id = subprocess.check_output(
            [cdc_bin, "cdc-encode", model, store], text=True
        ).strip()
        layout = store / "objects" / layout_id[:2] / layout_id[2:4] / f"{layout_id}.json"
        content_by_path[name] = json.loads(layout.read_text())["content_hash"]
        dest = restored / name
        dest.parent.mkdir(parents=True, exist_ok=True)
        subprocess.run([cdc_bin, "cdc-decode", store, layout_id, dest], check=True)
    verify_workspace(restored, expected)
    shutil.rmtree(restored)
    return store_contents(store, content_by_path)


def measure(source: Path, snapshots: dict, case: dict, cdc_bin: Path) -> dict:
    target = snapshots[case["target"]]
    target_files = {row["name"]: source / row["path"] for row in target["files"]}
    expected = expected_files(target)
    for name, path in target_files.items():
        if identity(path) != expected[name]:
            raise ValueError(f"input verification failed: {name}")

    with tempfile.TemporaryDirectory(prefix="vehicle-trial-", dir=source) as temp:
        root = Path(temp)
        target_root = root / "fresh"
        engine = case.get("engine", "TalosRepository")
        if engine == "study_cdc":
            if "base" in case:
                raise ValueError("the native CAS example is used only for independent snapshots")
            fresh, target_chunks, by_path = fresh_cas(cdc_bin, target_root, target_files, expected)
        else:
            repo = TalosRepository.init(target_root, offline=True)
            (target_root / ".talosignore").unlink(missing_ok=True)
            stage(target_root, target_files)
            rev, content = ingest(repo, expected, "target")
            fresh, target_chunks, by_path = store_contents(target_root / ".talos/store", content)
            remove_workspace_files(target_root, set(target_files))
            repo.checkout(rev, force=True)
            verify_workspace(target_root, expected)
            del repo
        shutil.rmtree(target_root)

        result = {
            "id": case["id"],
            "target": case["target"],
            "engine": engine,
            "target_files": len(target_files),
            "target_raw_bytes": sum(row["bytes"] for row in expected.values()),
            "fresh_target": fresh,
            "fresh_target_chunk_bytes_without_reuse": sum(
                target_chunks[chunk] for refs in by_path.values() for chunk in refs
            ),
            "zstd3_independent_file_bytes": zstd_snapshot(root, target_files, expected),
            "fresh_target_and_zstd_verified": True,
        }
        if "base" not in case:
            return result

        base = snapshots[case["base"]]
        base_files = {row["name"]: source / row["path"] for row in base["files"]}
        expected_base = expected_files(base)
        for name, path in base_files.items():
            if identity(path) != expected_base[name]:
                raise ValueError(f"base input verification failed: {name}")

        paired_root = root / "paired"
        repo = TalosRepository.init(paired_root, offline=True)
        (paired_root / ".talosignore").unlink(missing_ok=True)
        stage(paired_root, base_files)
        base_rev, content = ingest(repo, expected_base, "base")
        base_store, base_chunks, _ = store_contents(paired_root / ".talos/store", content)
        remove_workspace_files(paired_root, set(base_files))
        repo.checkout(base_rev, force=True)
        verify_workspace(paired_root, expected_base)
        remove_workspace_files(paired_root, set(base_files))

        stage(paired_root, target_files)
        rev, content = ingest(repo, expected, "target")
        paired, combined_chunks, combined_refs = store_contents(
            paired_root / ".talos/store", content
        )
        if combined_chunks != base_chunks | target_chunks or combined_refs != by_path:
            raise ValueError("paired CAS differs from union of independent content")
        remove_workspace_files(paired_root, set(target_files))
        repo.checkout(rev, force=True)
        verify_workspace(paired_root, expected)

        same_path = {name for name, row in expected.items() if expected_base.get(name) == row}
        base_identities = {row["sha256"] for row in expected_base.values()}
        whole = {name for name, row in expected.items() if row["sha256"] in base_identities}
        whole_chunks = {chunk for name in whole for chunk in by_path[name]}
        changed_reused = {
            chunk
            for name in expected.keys() - whole
            for chunk in by_path[name]
            if chunk in base_chunks
        }
        reuse = {
            "same_path_unchanged_files": len(same_path),
            "changed_same_path_files": len(expected.keys() & expected_base.keys()) - len(same_path),
            "added_paths": len(expected.keys() - expected_base.keys()),
            "removed_paths": len(expected_base.keys() - expected.keys()),
            "whole_file_reuse_any_base_path_files": len(whole),
            "whole_file_reuse_any_base_path_raw_bytes": sum(
                expected[name]["bytes"] for name in whole
            ),
            "unique_framed_bytes_referenced_by_whole_file_reuse": sum(
                target_chunks[chunk] for chunk in whole_chunks
            ),
            "unique_framed_bytes_reused_only_from_nonidentical_files": sum(
                target_chunks[chunk] for chunk in changed_reused - whole_chunks
            ),
        }
        result.update(
            base=case["base"],
            base_files=len(base_files),
            base_raw_bytes=sum(row["bytes"] for row in expected_base.values()),
            fresh_base=base_store,
            paired_total=paired,
            target_added_to_base={
                key: paired[key] - base_store[key]
                for key in (
                    "framed_chunk_count",
                    "framed_chunk_bytes",
                    "layout_count",
                    "layout_bytes",
                )
            },
            reuse=reuse,
            base_and_paired_target_verified=True,
        )
    return result


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path, help="vehicles directory under the corpus root")
    parser.add_argument("--case", action="append", help="measure only the named case (repeatable)")
    parser.add_argument("--dataset", type=Path, default=DATASET)
    parser.add_argument("--output", type=Path, default=RESULT)
    parser.add_argument("--cdc-bin", type=Path, default=CDC_EXAMPLE)
    parser.add_argument(
        "--prepare", action="store_true", help="fetch/extract and verify inputs only"
    )
    args = parser.parse_args()
    source = args.source.resolve()
    dataset = json.loads(args.dataset.read_text())
    cases = [case for case in dataset["cases"] if not args.case or case["id"] in args.case]
    if args.case and set(args.case) != {case["id"] for case in cases}:
        parser.error("unknown benchmark case")
    if args.prepare:
        needed = {case[key] for case in cases for key in ("base", "target") if key in case}
        prepare(source, dataset["snapshots"], needed)
        return
    results = []
    for case in cases:
        print(f"Measuring {case['id']}", flush=True)
        results.append(measure(source, dataset["snapshots"], case, args.cdc_bin.resolve()))
    data = {
        "schema": 1,
        "units": "bytes (logical file lengths)",
        "talos_revision": subprocess.check_output(
            ["git", "rev-parse", "HEAD"], cwd=ROOT, text=True
        ).strip(),
        "talosci": version("talosci"),
        "python": platform.python_version(),
        "zstd_cli": subprocess.check_output(["zstd", "--version"], text=True).strip(),
        "encoding": "raw-cdc",
        "results": results,
    }
    args.output.write_text(json.dumps(data, indent=2) + "\n")


if __name__ == "__main__":
    main()
