import argparse
import json
import os
import platform
import tempfile
from contextlib import contextmanager
from hashlib import file_digest, sha256
from pathlib import Path

from .corpus import plain_name, prepare, verify_inputs
from .measurement import compare, run_history

SOURCE_DIR = Path(__file__).resolve().parent
CHECKOUT = SOURCE_DIR.parents[2]
THREADS = 2


@contextmanager
def isolated_environment(work):
    temp = work / "tmp"
    config = work / "config"
    temp.mkdir()
    config.mkdir()
    settings = {
        "TALOS_CONFIG_DIR": str(config),
        "TMPDIR": str(temp),
        "TEMP": str(temp),
        "TMP": str(temp),
        "SQLITE_TMPDIR": str(temp),
        "RAYON_NUM_THREADS": str(THREADS),
    }
    previous = {key: os.environ.get(key) for key in settings}
    os.environ.update(settings)
    try:
        yield
    finally:
        for key, value in previous.items():
            if value is None:
                os.environ.pop(key, None)
            else:
                os.environ[key] = value


def sha256_file(path):
    with path.open("rb") as stream:
        return file_digest(stream, "sha256").hexdigest()


def paired_runs(native, repository, work, corpus, manifest, pairs, report):
    for index in range(pairs):
        trial = {}
        report["runs"].append(trial)
        for offset, model in enumerate(manifest["models"]):
            name = model["model"]
            modes = ("raw", "adaptive") if (index + offset) % 2 == 0 else ("adaptive", "raw")
            arms = trial[name] = {}
            for mode in modes:
                report["stage"] = {"pair": index + 1, "model": name, "mode": mode}
                arms[mode] = run_history(
                    native,
                    repository,
                    work / f"pair-{index + 1}",
                    corpus,
                    model,
                    mode,
                )


def run_study(sources, originals, scratch, *, pairs, label, prepare=prepare):
    if not __debug__:
        raise RuntimeError("Run this verification with Python assertions enabled.")
    assert 1 <= pairs <= 6 and sources
    assert len({source["model"] for source in sources}) == len(sources)
    originals = originals.resolve(strict=True)
    scratch = scratch.resolve(strict=True)
    assert originals.is_dir() and scratch.is_dir()
    assert not scratch.is_relative_to(CHECKOUT), "Supply a scratch directory outside the checkout"
    assert not scratch.is_relative_to(originals), (
        "Scratch must not be inside the originals directory"
    )
    report = {
        "schema": 1,
        "complete": False,
        "label": plain_name(label),
        "system": platform.system(),
        "machine": platform.machine(),
        "python_version": platform.python_version(),
        "rayon_threads": THREADS,
        "source_pins_sha256": sha256(json.dumps(sources, sort_keys=True).encode()).hexdigest(),
        "script_sha256": {
            filename: sha256_file(SOURCE_DIR / filename)
            for filename in ("archives.py", "corpus.py", "benchmark.py", "measurement.py")
        },
        "requested_pairs": pairs,
        "runs": [],
        "stage": "prepare",
    }
    run_root = Path(tempfile.mkdtemp(prefix="adaptive-history-", dir=scratch))
    destination = run_root / "report.json"
    print(f"Report: {destination}", flush=True)
    try:
        with tempfile.TemporaryDirectory(prefix="work-", dir=run_root) as temp:
            work = Path(temp)
            corpus = work / "corpus"
            manifest = prepare(sources, originals, corpus)
            report["corpus"] = manifest
            report["stage"] = "load-bindings"
            with isolated_environment(work):
                from talos_ci import _native
                from talos_ci.vcs import TalosRepository

                native_path = Path(_native.__file__).resolve()
                native_digest = sha256_file(native_path)
                report["native"] = {
                    "filename": native_path.name,
                    "sha256": native_digest,
                    "core_version": _native.core_version(),
                }
                paired_runs(_native, TalosRepository, work, corpus, manifest, pairs, report)
                assert sha256_file(native_path) == native_digest, (
                    "Native extension changed during the run"
                )
            report["stage"] = "compare"
            verify_inputs(corpus, manifest)
            comparison = {
                model["model"]: compare(model["model"], report["runs"])
                for model in manifest["models"]
            }
        report["comparison"] = comparison
        report["gate_met"] = all(
            row["retained_at_least_10_percent_less"] and row["checkout_median_within_2x"]
            for row in comparison.values()
        )
        report["stage"] = "complete"
        report["complete"] = True
    except BaseException as error:
        report["error_type"] = type(error).__name__
        raise
    finally:
        with destination.open("x", encoding="utf-8") as stream:
            json.dump(report, stream, indent=2)
            stream.write("\n")
    return destination, report


def main():
    parser = argparse.ArgumentParser(
        description="Compare adaptive and ordinary raw-cdc on pinned ZIP histories."
    )
    parser.add_argument(
        "--originals", type=Path, required=True, help="Directory of manually acquired model files."
    )
    parser.add_argument(
        "--scratch", type=Path, required=True, help="Existing work directory outside the checkout."
    )
    parser.add_argument(
        "--label", required=True, help="Build label using only ASCII letters, digits, _, - or ."
    )
    parser.add_argument(
        "--pairs", type=int, choices=range(1, 7), default=3, help="Fresh pairs per model."
    )
    args = parser.parse_args()
    sources = json.loads((SOURCE_DIR / "sources.json").read_text(encoding="utf-8"))
    _, report = run_study(sources, args.originals, args.scratch, pairs=args.pairs, label=args.label)
    for model, comparison in report["comparison"].items():
        raw = comparison["raw"]["frame_plus_layout_bytes"]
        adaptive = comparison["adaptive"]["frame_plus_layout_bytes"]
        ratio = comparison["checkout_median_ratio"]
        print(f"{model}: {raw:,} -> {adaptive:,} bytes; checkout median {ratio:.2f}x raw")
    return 0 if report["gate_met"] else 2


if __name__ == "__main__":
    raise SystemExit(main())
