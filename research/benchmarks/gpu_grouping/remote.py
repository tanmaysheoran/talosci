import gzip
import hashlib
import json
import os
import platform
import subprocess
import tempfile
import urllib.request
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
    process = subprocess.run(
        [binary, *fetch(directory)],
        check=False,
        env=env,
        capture_output=True,
        text=True,
        timeout=900,
    )
    if process.returncode:
        raise RuntimeError(process.stderr[-4000:])
    report = json.loads(process.stdout)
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
