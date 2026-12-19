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
                if not line.startswith("profile "):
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
        {"forward", "reverse", "decode", "quads", "replay"} if cuda else set(),
    )
    if cuda and (calls["quads"] != 1 or calls["replay"] != 3174):
        raise ValueError(f"Expected a full quad match and every DrivAer replay block: {calls}")
    layouts = dict(re.findall(r"target case/constant/polyMesh/(\w+) .* layout=([0-9a-f]+)", log))
    if (
        len(layouts) != 7
        or "verified all 7 files" not in log
        or log.count("encoding=polymesh-delta-v1") != 4
        or "target new_framed_chunk_bytes=1344648290 new_layout_json_bytes=2285564" not in log
    ):
        raise ValueError("Incomplete checkout or unexpected fallback/storage size")
    timings = {k: float(v) for k, v in re.findall(r"^([a-z ]+): ([0-9.]+) s$", log, re.MULTILINE)}
    profile = {}
    for line in log.splitlines():
        if line.startswith("profile "):
            record = json.loads(line.removeprefix("profile "))
            profile[record["operation"]] = {
                name: values["wall_us"] / 1e6 for name, values in record["stages"].items()
            }
    return {
        "seconds": timings,
        "inclusive_stage_seconds": profile,
        "calls": calls,
        "target_layouts": layouts,
        "verified_files": 7,
        "peak_rss_kib": int(re.search(r"peak resident memory: (\d+)", log)[1]),
        "sampled_peak_additional_disk_bytes": int(
            re.search(r"sampled_peak_additional_filesystem_bytes=(\d+)", log)[1]
        ),
    }


def main(work, library, output):
    if shutil.disk_usage(work).free < 48 * 2**30:
        raise RuntimeError("Allow 48 GiB scratch for archives, inputs and temporary repository")
    if not shutil.which("cargo"):
        from puccinialin import setup_rust

        os.environ.update(setup_rust(work / "rust"))
    cpu = {k: v for k, v in os.environ.items() if not k.startswith("TALOS_POLYMESH_")}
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
            "--quiet",
            "--locked",
            "--release",
            "-p",
            "talos-core",
            "--features",
            "profile-polymesh",
            "--example",
            "polymesh_points",
            "--example",
            "polymesh_vcs_bench",
        ],
        check=True,
    )
    tests = [
        "cargo",
        "test",
        "--quiet",
        "--locked",
        "--release",
        "-p",
        "talos-core",
        "--lib",
        "polymesh::",
    ]
    subprocess.run(tests, check=True, env=cuda)
    subprocess.run(
        [*tests[:-1], "device_rejects_invalid_polygons", "--", "--ignored"],
        check=True,
        env=cuda,
    )
    smoke = subprocess.run(
        [*tests[:-1], "mixed_quad_matching_and_replay", "--", "--nocapture"],
        check=False,
        env=cuda,
        text=True,
        stderr=subprocess.PIPE,
    )
    if (
        smoke.returncode
        or any(TRACE + op not in smoke.stderr for op in ("quads", "replay"))
        or TRACE + "fallback" in smoke.stderr
    ):
        raise RuntimeError(f"Native topology CUDA probe failed: {smoke.stderr[-1500:]}")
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
        "protocol": "One process per trial, CUDA then CPU, same host. Fresh stores. "
        "Standalone points also compare the prior full residual transfer path.",
    }
    reference = json.loads((ROOT / "research/results/polymesh-t4.json").read_text())["benchmark"]
    for operation, key in ((repository, "target_layouts"), (points, "patch_sha256")):
        results = {}
        variants = {"cuda": cuda, "cpu": cpu}
        if operation is points:
            variants["cuda_full_residuals"] = cuda | {"TALOS_POLYMESH_GPU_RESIDUALS": "1"}
        for name, env in variants.items():
            print(f"{operation.__name__}: {name}", flush=True)
            result = operation(base, target, work, env, name != "cpu")
            if result[key] != reference[operation.__name__]["cpu"][key]:
                raise ValueError(f"{name}: {key} differs from the original CPU codec")
            results[name] = result
            print("checkpoint", operation.__name__, name, json.dumps(result), flush=True)
            print(result.get("seconds", result), flush=True)
        report[operation.__name__] = results
    output.write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    main(*map(Path, sys.argv[1:]))
