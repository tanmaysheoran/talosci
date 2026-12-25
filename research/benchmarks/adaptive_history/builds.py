import argparse
import json
import os
import statistics
import subprocess
import sys
import time
from pathlib import Path

from .benchmark import CHECKOUT, SOURCE_DIR, THREADS, sha256_file


def sync_delay(scratch):
    """Return the median milliseconds that the disk needs to make one small file durable."""
    path, samples = scratch / "sync-probe", []
    for _ in range(21):
        with path.open("wb") as file:
            file.write(bytes(4096))
            file.flush()
            start = time.perf_counter_ns()
            os.fsync(file.fileno())
            samples.append((time.perf_counter_ns() - start) / 1e6)
    path.unlink()
    return statistics.median(samples)


def conditions(scratch):
    return {"sync_ms": round(sync_delay(scratch), 1), "load": round(os.getloadavg()[0], 1)}


def quiet_pair(builds, inputs, scratch, family, limits, attempts):
    """Run both builds back to back. Repeat the pair if other programs were busy around it.

    The one-minute load average also counts programs that wait for the disk, so it shows
    interruptions that fall between two sync measurements.
    """

    def quiet(state):
        return all(state[name] <= limit for name, limit in limits.items())

    for attempt in range(attempts):
        while not quiet(state := conditions(scratch)):
            time.sleep(5)
        states, pair = [state], {}
        for name, build in builds:
            pair[name] = run(build, inputs, scratch, family)
            states.append(conditions(scratch))
        if all(map(quiet, states)):
            return pair, states, attempt
    raise RuntimeError("The machine stayed busy. Try again later.")


def run(build, inputs, scratch, family):
    """Run one fresh pair in a separate process that imports Talos from the given folder."""
    command = [
        sys.executable,
        "-B",
        "-m",
        f"{__package__}.families",
        "--label",
        "build",
        "--pairs",
        "1",
    ]
    command += ["--inputs", str(inputs), "--scratch", str(scratch)]
    command += ["--family", family]
    environment = {**os.environ, "PYTHONPATH": str(build)}
    output = subprocess.run(
        command, cwd=CHECKOUT, env=environment, check=True, capture_output=True, text=True
    ).stdout
    report = json.loads(
        Path(output.split("Report: ", 1)[1].splitlines()[0]).read_text(encoding="utf-8")
    )
    assert report["complete"]
    return report


def summarize(reports):
    """Take medians over the runs of one build. Stored bytes must agree in every run."""
    models = {}
    for name in reports[0]["comparison"]:
        arms = models[name] = {}
        for arm in ("raw", "adaptive"):
            trials = [report["runs"][0][name][arm] for report in reports]
            (stored,) = {trial["retained_frame_plus_layout_bytes"] for trial in trials}

            def spread(phase, rows):
                samples = [row[phase]["wall_ns"] / 1e6 for row in rows]
                median, low, high = statistics.median(samples), min(samples), max(samples)
                return {"median": round(median, 1), "min": round(low, 1), "max": round(high, 1)}

            arms[arm] = {
                "stored_bytes": stored,
                "add_ms": [
                    spread("add", rows)
                    for rows in zip(*(trial["revisions"] for trial in trials), strict=True)
                ],
                "checkout_ms": spread("checkout", [r for t in trials for r in t["revisions"]]),
            }
    return models


def main():
    parser = argparse.ArgumentParser(
        description="Alternate two Talos builds on the same pinned histories."
    )
    parser.add_argument("--before", type=Path, required=True, help="Folder that holds talos_ci.")
    parser.add_argument("--after", type=Path, required=True, help="Folder that holds talos_ci.")
    parser.add_argument("--inputs", type=Path, required=True)
    parser.add_argument("--scratch", type=Path, required=True)
    parser.add_argument("--family", action="append", required=True)
    parser.add_argument("--rounds", type=int, choices=range(1, 16), default=5)
    parser.add_argument("--sync-limit-ms", type=float, default=10.0)
    parser.add_argument("--load-limit", type=float, default=4.0)
    parser.add_argument("--attempts", type=int, default=20, help="Tries for each pair.")
    args = parser.parse_args()
    builds = {"before": args.before.resolve(strict=True), "after": args.after.resolve(strict=True)}
    limits = {"sync_ms": args.sync_limit_ms, "load": args.load_limit}
    models, digests = {name: {} for name in builds}, {name: set() for name in builds}
    observed, discarded = {}, 0
    for family in args.family:
        reports, observed[family] = {name: [] for name in builds}, []
        for index in range(args.rounds):
            order = list(builds.items())[:: 1 if index % 2 == 0 else -1]
            pair, states, repeats = quiet_pair(
                order, args.inputs, args.scratch, family, limits, args.attempts
            )
            discarded += repeats
            observed[family].append(states)
            for name, report in pair.items():
                reports[name].append(report)
                digests[name].add(report["native"]["sha256"])
            print(f"{family} {index + 1}/{args.rounds} {states}", file=sys.stderr, flush=True)
        for name, runs in reports.items():
            models[name].update(summarize(runs))
    digests = {name: found.pop() for name, found in digests.items() if len(found) == 1}
    assert len(set(digests.values())) == 2, "Each folder must hold one build, and they must differ"
    result = {
        "schema": 1,
        "rounds": args.rounds,
        "rayon_threads": THREADS,
        "limits": limits,
        "conditions": observed,
        "discarded_pairs": discarded,
        "native_sha256": digests,
        "script_sha256": sha256_file(SOURCE_DIR / "builds.py"),
        "builds": models,
    }
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
