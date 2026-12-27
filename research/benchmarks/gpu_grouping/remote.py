import gzip
import hashlib
import json
import os
import platform
import subprocess
import tempfile
import urllib.request
from collections import Counter
from pathlib import Path


def fetch(directory):
    fixtures = json.loads(Path("/content/sources.json").read_text())["fixtures"]
    paths = []
    for name in ("counter.unitsmm.STL", "woman.stl"):
        item = next(row for row in fixtures if row["path"] == name)
        with urllib.request.urlopen(item["url"], timeout=90) as response:
            data = response.read(item["bytes"] + 1)
        if len(data) != item["bytes"] or hashlib.sha256(data).hexdigest() != item["sha256"]:
            raise ValueError(f"Invalid fixture {name}")
        path = directory / name
        path.write_bytes(data)
        paths.append(path)
    return paths


def history_inputs():
    root = Path("/content/histories")
    provenance = json.loads((root / "sources.json").read_text())
    paths = []
    for name, expected in provenance["inputs"].items():
        folder = root / name
        if folder.is_file():
            actual = hashlib.sha256(folder.read_bytes()).hexdigest()
        else:
            actual = {p.name: hashlib.sha256(p.read_bytes()).hexdigest() for p in folder.iterdir()}
        if actual != expected:
            raise ValueError(f"Changed history input: {name}")
        paths.append(folder)
    return paths, {"drivaer": provenance}


def compile_cuda(directory):
    source = Path("/content/rank.cu")
    digest = hashlib.sha256(source.read_bytes()).hexdigest()
    if digest != os.environ["TALOS_GROUPING_CUDA_SHA256"]:
        raise ValueError("Wrong CUDA source")
    library = directory / "rank.so"
    args = ["nvcc", "-O3", "-std=c++17", "-arch=sm_75", "-Xcompiler=-fPIC", "--shared"]
    subprocess.run([*args, source, "-o", library], check=True, timeout=180)
    version = subprocess.check_output(["nvcc", "--version"], text=True).strip()
    return library, {"nvcc": version, "cuda_source_sha256": digest}


def timed_process(directory, binary, args, env):
    log = directory / "gpu.csv"
    monitor = [
        "nvidia-smi",
        "--query-gpu=pstate,clocks.mem,clocks.sm,pcie.link.gen.current",
        "--format=csv,noheader,nounits",
        "--loop-ms=500",
    ]
    with log.open("w") as output, subprocess.Popen(monitor, stdout=output) as telemetry:
        try:
            process = subprocess.run(
                [binary, *args],
                check=False,
                env=env,
                capture_output=True,
                text=True,
                timeout=3000 if "--history" in args else 900,
            )
        finally:
            telemetry.terminate()
    if process.returncode:
        raise RuntimeError(process.stderr[-4000:])
    report = json.loads(process.stdout)
    report["state_memory_sm_pcie"] = dict(Counter(log.read_text().splitlines()))
    return report


def benchmark(directory):
    binary = directory / "talos-gpu-grouping"
    code = gzip.decompress(Path("/content/study.gz").read_bytes())
    digest = hashlib.sha256(code).hexdigest()
    if digest != os.environ["TALOS_GROUPING_SHA256"]:
        raise ValueError("Wrong benchmark executable")
    binary.write_bytes(code)
    binary.chmod(0o700)
    env = os.environ | {"RAYON_NUM_THREADS": "2", "XDG_RUNTIME_DIR": str(directory)}
    egl = Path("/usr/lib64-nvidia/libEGL_nvidia.so.0")
    if egl.is_file():
        icd = directory / "nvidia.json"
        icd.write_text(
            json.dumps(
                {
                    "file_format_version": "1.0.0",
                    "ICD": {"library_path": str(egl), "api_version": "1.3.0"},
                }
            )
        )
        env["VK_ICD_FILENAMES"] = str(icd)
    mode = env.get("TALOS_GROUPING_MODE", "single")
    extra = {}
    if mode == "history":
        args, extra = history_inputs()
    elif mode == "stream":
        args = ["--stream"]
    else:
        args = fetch(directory)
    if mode in ("rank", "history"):
        library, cuda = compile_cuda(directory)
        extra.update(cuda)
        args = [f"--{mode}", library, *args]
    report = timed_process(directory, binary, args, env)
    report.update(extra)
    if (
        report["device"] != "DiscreteGpu"
        or report["backend"] != "Vulkan"
        or "T4" not in report["gpu"]
    ):
        raise RuntimeError("Expected a discrete Vulkan T4")
    report.update(
        binary_sha256=digest,
        cpu_affinity=len(os.sched_getaffinity(0)),
        platform=platform.platform(),
        cpu=next(
            line.split(":", 1)[1].strip()
            for line in Path("/proc/cpuinfo").read_text().splitlines()
            if line.startswith("model name")
        ),
    )
    return report


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(dir="/content") as folder:
        result = benchmark(Path(folder))
        Path("/content/trials.json").write_text(json.dumps(result, indent=2) + "\n")
        print(result["gpu"], [(r["name"], r["verified_trials"]) for r in result["results"]])
