"""Benchmark standalone compression and byte-exact binary deltas on OpenFOAM points."""

import argparse
import fcntl
import hashlib
import json
import os
import platform
import shutil
import statistics
import subprocess
import tempfile
import time
from dataclasses import dataclass
from pathlib import Path

SCRATCH_ROOT = Path("/tmp/opencode")
LOCK_PATH = SCRATCH_ROOT / "mesh-study.lock"
RESULT_PATH = Path(__file__).resolve().parents[1] / "results" / "baselines.json"
CASES = ("local", "permuted", "permuted10", "unrelated")
TRIALS = 3
ENV = {
    key: value
    for key, value in os.environ.items()
    if key not in {"GZIP", "XZ_DEFAULTS", "XZ_OPT", "XDELTA", "ZSTD_CLEVEL", "ZSTD_NBTHREADS"}
}
ENV["LC_ALL"] = "C"


@dataclass(frozen=True)
class Codec:
    name: str
    encode: tuple[str, ...]
    decode: tuple[str, ...]
    stdout_output: bool = True
    delta: bool = False


CODECS = (
    Codec("gzip-6", ("gzip", "-6", "-n", "-c", "{target}"), ("gzip", "-d", "-c", "{encoded}")),
    *(
        Codec(
            f"zstd-{level}",
            ("zstd", f"-{level}", "--single-thread", "-q", "-c", "--", "{target}"),
            ("zstd", "-d", "-q", "-c", "--", "{encoded}"),
        )
        for level in (3, 9, 19)
    ),
    Codec(
        "lz4",
        ("lz4", "-1", "-T1", "-q", "-c", "{target}"),
        ("lz4", "-d", "-q", "-c", "{encoded}"),
    ),
    Codec(
        "xz-6",
        ("xz", "-6", "-T1", "-c", "--", "{target}"),
        ("xz", "-d", "-T1", "-c", "--", "{encoded}"),
    ),
    Codec(
        "xdelta3",
        ("xdelta3", "-e", "-3", "-S", "lzma", "-D", "-A", "-s", "{base}", "{target}", "{encoded}"),
        ("xdelta3", "-d", "-D", "-R", "-s", "{base}", "{encoded}", "{decoded}"),
        stdout_output=False,
        delta=True,
    ),
    Codec(
        "bsdiff",
        ("bsdiff", "{base}", "{target}", "{encoded}"),
        ("bspatch", "{base}", "{decoded}", "{encoded}"),
        stdout_output=False,
        delta=True,
    ),
)


def sha256(path: Path) -> str:
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def tool_metadata(tools_dir: Path) -> dict:
    version_flags = {
        "gzip": "--version",
        "zstd": "--version",
        "lz4": "-V",
        "xz": "--version",
        "xdelta3": "-V",
    }
    # POSIX shell 'time' and BSD time do not support GNU time's RSS output format.
    time_tool = tools_dir / "time"
    if not time_tool.is_file():
        path = shutil.which("time")
        if path is None:
            raise SystemExit("Missing GNU time; install it or pass its directory with --tools-dir")
        time_tool = Path(path)
    time_version = (
        subprocess.check_output(
            [str(time_tool), "--version"], env=ENV, stderr=subprocess.STDOUT, text=True
        )
        .splitlines()[0]
        .strip()
    )
    if "gnu time" not in time_version.lower():
        raise SystemExit(f"GNU time is required, found {time_version!r}")

    tools = {
        "time": {
            "path": str(time_tool.resolve()),
            "sha256": sha256(time_tool),
            "version": time_version,
        }
    }
    for name in dict.fromkeys(
        command[0] for codec in CODECS for command in (codec.encode, codec.decode)
    ):
        candidate = tools_dir / name
        path = shutil.which(str(candidate)) or shutil.which(name)
        if path is None:
            raise SystemExit(f"Missing {name}; install it or pass its directory with --tools-dir")
        executable = Path(path).resolve()
        tools[name] = {"path": str(executable), "sha256": sha256(executable)}
        if name in version_flags:
            version = subprocess.check_output(
                [str(executable), version_flags[name]], env=ENV, stderr=subprocess.STDOUT, text=True
            )
            tools[name]["version"] = version.splitlines()[0].strip()
    return tools


def measure(
    argv: list[str], stdout_path: Path, time_tool: str, rss_path: Path
) -> tuple[float, int]:
    # A small GNU time process spawns the codec, so its reported RSS does not inherit
    # Python's own much larger RSS floor during the child's pre-exec interval.
    with stdout_path.open("wb") as stdout:
        start = time.perf_counter()
        subprocess.run(
            [time_tool, "-f", "%M", "-o", str(rss_path), "--", *argv],
            env=ENV,
            stdout=stdout,
            check=True,
        )
        elapsed = time.perf_counter() - start
    return elapsed, int(rss_path.read_text(encoding="ascii").strip())


def benchmark(codec: Codec, case: str, files: dict[str, Path], tools: dict, scratch: Path) -> dict:
    encoded = scratch / "encoded"
    decoded = scratch / "decoded"
    rss_path = scratch / "rss"
    paths = {"target": files[case], "base": files["base"], "encoded": encoded, "decoded": decoded}
    encode, decode = (
        [tools[command[0]]["path"], *(arg.format_map(paths) for arg in command[1:])]
        for command in (codec.encode, codec.decode)
    )
    expected = files[case].read_bytes()
    trials = []
    for _ in range(TRIALS):
        encoded.unlink(missing_ok=True)
        decoded.unlink(missing_ok=True)
        encode_s, encode_rss = measure(
            encode,
            encoded if codec.stdout_output else Path(os.devnull),
            tools["time"]["path"],
            rss_path,
        )
        decode_s, decode_rss = measure(
            decode,
            decoded if codec.stdout_output else Path(os.devnull),
            tools["time"]["path"],
            rss_path,
        )
        if decoded.read_bytes() != expected:
            raise RuntimeError(f"Decode mismatch: {case} / {codec.name}, trial {len(trials) + 1}")
        trials.append(
            {
                "bytes": encoded.stat().st_size,
                "encoded_sha256": sha256(encoded),
                "encode_s": encode_s,
                "decode_s": decode_s,
                "encode_rss_kib": encode_rss,
                "decode_rss_kib": decode_rss,
            }
        )
    if len({trial["encoded_sha256"] for trial in trials}) != 1:
        raise RuntimeError(f"Non-reproducible encoded output: {case} / {codec.name}")

    return {
        "case": case,
        "method": codec.name,
        "kind": "delta" if codec.delta else "snapshot",
        "bytes": trials[0]["bytes"],
        "encoded_sha256": trials[0]["encoded_sha256"],
        "encode_s": statistics.median(trial["encode_s"] for trial in trials),
        "decode_s": statistics.median(trial["decode_s"] for trial in trials),
        "rss_kib": max(max(trial["encode_rss_kib"], trial["decode_rss_kib"]) for trial in trials),
        "verified": True,
        "trials": trials,
    }


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "input_root", type=Path, help="Directory with base/points and the four target cases"
    )
    parser.add_argument(
        "--tools-dir",
        type=Path,
        default=SCRATCH_ROOT / "mesh-study-tools/usr/bin",
        help="Directory of locally installed CLIs, checked before PATH",
    )
    parser.add_argument("--output", type=Path, default=RESULT_PATH)
    args = parser.parse_args()
    root = args.input_root.resolve()
    files = {case: root / case / "points" for case in ("base", *CASES)}
    missing = [str(path) for path in files.values() if not path.is_file()]
    if missing:
        parser.error("missing input files: " + ", ".join(missing))

    SCRATCH_ROOT.mkdir(parents=True, exist_ok=True)
    with LOCK_PATH.open("a") as lock, tempfile.TemporaryDirectory(dir=SCRATCH_ROOT) as workdir:
        fcntl.flock(lock, fcntl.LOCK_EX)
        scratch = Path(workdir)
        tools = tool_metadata(args.tools_dir.resolve())
        inputs = {
            case: {"bytes": path.stat().st_size, "sha256": sha256(path)}
            for case, path in files.items()
        }
        base_snapshots = {
            codec.name: benchmark(codec, "base", files, tools, scratch)
            for codec in CODECS
            if not codec.delta
        }
        rows = []
        for case in CASES:
            for codec in CODECS:
                row = benchmark(codec, case, files, tools, scratch)
                base_method = "zstd-3" if codec.delta else codec.name
                base_bytes = base_snapshots[base_method]["bytes"]
                row.update(
                    input_bytes=inputs[case]["bytes"],
                    input_sha256=inputs[case]["sha256"],
                    base_method=base_method,
                    base_bytes=base_bytes,
                    base_plus_target_bytes=base_bytes + row["bytes"],
                )
                rows.append(row)
        for case, path in files.items():
            if sha256(path) != inputs[case]["sha256"]:
                raise RuntimeError(f"Input changed during benchmark: {path}")

    result = {
        "input_root": str(root),
        "inputs": inputs,
        "platform": platform.platform(),
        "tools": tools,
        "configs": {
            codec.name: {
                "encode_argv": codec.encode,
                "decode_argv": codec.decode,
                "output": "stdout" if codec.stdout_output else "file argument",
            }
            for codec in CODECS
        },
        "measurement": {
            "trials": TRIALS,
            "lock": str(LOCK_PATH),
            "timing": (
                "Median wall seconds, including GNU time wrapper startup, codec process startup, "
                "file I/O and child exit; "
                "no fsync or cache flush. Hashing and full byte comparison occur outside the timed commands."
            ),
            "rss": (
                "Maximum Linux child peak RSS (GNU time %M, KiB) across encode and decode and all "
                "trials. Measures each codec subprocess's peak resident set; excludes the Python "
                "harness and GNU time wrapper, and does not sum peaks across processes."
            ),
            "threads": "One compression/decompression thread; no concurrent benchmark jobs under the lock.",
            "storage": (
                "bytes is the complete encoded file or patch. base_bytes is a separately compressed "
                "base snapshot using the same codec as a target snapshot, or zstd-3 for deltas. "
                "Delta timings assume the uncompressed base is already present."
            ),
        },
        "base_snapshots": base_snapshots,
        "rows": rows,
    }
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
