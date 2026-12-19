"""Compare native CPU and CUDA on both full AutoCFD5 coarse polyMesh revisions."""

import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
from collections import Counter
from pathlib import Path
from time import perf_counter

ROOT = Path(__file__).resolve().parents[2]
EXAMPLES = ROOT / "target/release/examples"
PAIRING_SHA256 = "b47c912586bb0accce21e01e82a87f5a4d765a2adeaa36eadd9a8d7bfb049ed8"
TRACE = "talos-polymesh-cuda: "


def sha(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def inputs(corpus, work):
    """Extract just the 14 known members; check each file against the v5 inventory."""
    originals = json.loads((ROOT / "research/results/full.json").read_text())
    manifest = json.loads((ROOT / "corpus/manifest.json").read_text())
    for tag, role in (("2a", "base"), ("2b", "target")):
        archive = next(row for row in manifest["entries"] if f"/Case_{tag}_DrivAer_" in row["path"])
        dest = work / role
        dest.mkdir()
        expected = originals[role]
        with tarfile.open(corpus / archive["path"], "r|gz", bufsize=1 << 20) as tar:
            for member in tar:
                name = Path(member.name).name
                if not member.isfile() or not member.name.endswith(f"/constant/polyMesh/{name}"):
                    continue
                if name not in expected or member.size != expected[name]["size"]:
                    raise ValueError(f"{role}: unexpected member: {member.name}")
                with tar.extractfile(member) as src, (dest / name).open("xb") as out:
                    shutil.copyfileobj(src, out, 1 << 20)
        for name, record in expected.items():
            if sha(dest / name) != record["sha256"]:
                raise ValueError(f"{role}: incorrect SHA-256: {name}")
        yield dest


def run(tool, args, env, required):
    """Capture dispatch counts, forwarding phase times while the benchmark runs."""
    start = perf_counter()
    lines, calls = [], Counter()
    with subprocess.Popen(
        [EXAMPLES / tool, *args],
        env=env,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
    ) as proc:
        for line in proc.stdout:
            line = line.rstrip()
            if line.startswith(TRACE):
                calls[line.removeprefix(TRACE)] += 1
            else:
                print(line, flush=True)
                lines.append(line)
        if proc.wait():
            raise RuntimeError(f"{tool} failed with status {proc.returncode}")
    if set(calls) != required:
        raise RuntimeError(f"{tool}: expected {required}, got {calls}")
    return round(perf_counter() - start, 3), calls, "\n".join(lines)


def points(base, target, work, env, cuda):
    with tempfile.TemporaryDirectory(dir=work) as temp:
        patch, pairing, restored = (Path(temp) / f for f in ("patch", "pairing", "restored"))
        encode, calls, _ = run(
            "polymesh_points",
            ["encode", base / "points", target / "points", patch, pairing, temp],
            env,
            {"forward", "reverse"} if cuda else set(),
        )
        if sha(pairing) != PAIRING_SHA256:
            raise ValueError("Reciprocal labels differ from the published CPU pairing")
        decode, inverse, _ = run(
            "polymesh_points",
            ["decode", base / "points", patch, restored],
            env,
            {"decode"} if cuda else set(),
        )
        subprocess.run(["cmp", target / "points", restored], check=True)
        return {
            "encode_s": encode,
            "decode_s": decode,
            "calls": calls + inverse,
            "pairing_sha256": PAIRING_SHA256,
            "patch_sha256": sha(patch),
            "patch_bytes": patch.stat().st_size,
        }


def repository(base, target, work, env, cuda):
    if cuda:
        # Exercise the actual saved setting, not an explicit library override.
        env = env.copy()
        env.pop("TALOS_POLYMESH_CUDA")
    _, calls, log = run(
        "polymesh_vcs_bench",
        [base, target, work],
        env,
        {"forward", "reverse", "decode"} if cuda else set(),
    )
    layouts = dict(re.findall(r"target case/constant/polyMesh/(\w+) .* layout=([0-9a-f]+)", log))
    if (
        len(layouts) != 7
        or "verified all 7 files" not in log
        or log.count("encoding=polymesh-delta-v1") != 4
        or "target new_framed_chunk_bytes=1344648290 new_layout_json_bytes=2285564" not in log
    ):
        raise ValueError("Incomplete checkout or unexpected fallback/storage size")
    timings = {k: float(v) for k, v in re.findall(r"^([a-z ]+): ([0-9.]+) s$", log, re.MULTILINE)}
    return {
        "seconds": timings,
        "calls": calls,
        "target_layouts": layouts,
        "verified_files": 7,
        "peak_rss_kib": int(re.search(r"peak resident memory: (\d+)", log)[1]),
    }


def main(work, library, output):
    if shutil.disk_usage(work).free < 48 * 2**30:
        raise RuntimeError("Allow 48 GiB scratch for archives, inputs and temporary repository")
    if not shutil.which("cargo"):
        from puccinialin import setup_rust

        os.environ.update(setup_rust(work / "rust"))
    cpu = {k: v for k, v in os.environ.items() if not k.startswith("TALOS_POLYMESH_CUDA")}
    cpu["TALOS_CONFIG_DIR"] = str(work / "cpu-config")
    settings = work / "cuda-config"
    settings.mkdir()
    (settings / "config.toml").write_text("[compute]\ngpu = true\n")
    cuda = cpu | {
        "TALOS_CONFIG_DIR": str(settings),
        "TALOS_POLYMESH_CUDA": str(library),
        "TALOS_POLYMESH_CUDA_TRACE": "1",
    }
    subprocess.run(
        [
            "cargo",
            "build",
            "--locked",
            "--release",
            "-p",
            "talos-core",
            "--example",
            "polymesh_points",
            "--example",
            "polymesh_vcs_bench",
        ],
        check=True,
    )
    subprocess.run(
        ["cargo", "test", "--locked", "--release", "-p", "talos-core", "--lib", "polymesh::"],
        check=True,
        env=cuda,
    )
    # Prove the built-in two-codec library compiles and runs before fetching 7 GB.
    probe = subprocess.run(
        [
            "cargo",
            "test",
            "--locked",
            "--release",
            "-p",
            "talos-core",
            "--test",
            "ugrid",
            "every_variant_roundtrips",
            "--",
            "--nocapture",
        ],
        check=True,
        env=cuda | {"TALOS_UGRID_CUDA_TRACE": "1"},
        text=True,
        stderr=subprocess.PIPE,
    )
    if (
        "talos-ugrid-cuda: decode" not in probe.stderr
        or "talos-ugrid-cuda: fallback" in probe.stderr
    ):
        raise RuntimeError(f"Automatic CUDA setup failed: {probe.stderr[-1500:]}")
    corpus = work / "corpus"
    subprocess.run(
        [
            sys.executable,
            "scripts/fetch-corpus.py",
            "--dir",
            corpus,
            "--set",
            "autocfd5-drivaer-coarse",
        ],
        check=True,
    )
    base, target = inputs(corpus, work)
    report = {
        "rayon_threads": int(cpu["RAYON_NUM_THREADS"]),
        "library_sha256": sha(library),
        "inputs": "research/results/full.json:base,target",
        "protocol": "One cold process per trial, CPU then CUDA, same host. Fresh stores.",
    }
    for operation, key in ((points, "patch_sha256"), (repository, "target_layouts")):
        results = {}
        for name, env in (("cpu", cpu), ("cuda", cuda)):
            print(f"{operation.__name__}: {name}", flush=True)
            results[name] = operation(base, target, work, env, name == "cuda")
            print(json.dumps(results[name]), flush=True)
        if results["cpu"][key] != results["cuda"][key]:
            raise ValueError(f"CPU and GPU disagree on {key}")
        report[operation.__name__] = results
    output.write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    main(*map(Path, sys.argv[1:]))
