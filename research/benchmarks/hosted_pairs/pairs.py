import argparse
import json
import os
import random
import shutil
import ssl
import statistics
import subprocess
import sys
import tempfile
import time
from contextlib import contextmanager
from pathlib import Path

import httpx
import talos_ci.remote.http as remote_http
from talos_ci import TalosRepository
from talos_ci.remote import clone_remote, fetch_remote, push_remote

SEED = 20261225
RESAMPLES = 4000
BRANCH = "main"
TRACKING = "refs/remotes/origin/main"


@contextmanager
def serving(root: Path, *switches: str, environment: dict[str, str] | None = None):
    root.mkdir()
    command = [sys.executable, str(Path(__file__).with_name("server.py")), str(root), *switches]
    process = subprocess.Popen(command, stdout=subprocess.PIPE, text=True, env=environment)
    try:
        info = json.loads(process.stdout.readline())
        context = ssl.create_default_context(cafile=info["cert"])
        requests = []
        with httpx.Client(
            verify=context,
            trust_env=False,
            timeout=120,
            event_hooks={"request": [requests.append]},
        ) as client:
            yield info, client, requests
    finally:
        process.terminate()
        process.wait(30)
        process.stdout.close()


@contextmanager
def credentials(*servers: dict):
    saved = remote_http.credentials
    remote_http.credentials = lambda *_: {item["origin"]: item["token"] for item in servers}
    try:
        yield
    finally:
        remote_http.credentials = saved


@contextmanager
def transfer_mode(mode: str):
    before = os.environ.get("TALOS_TRANSFER_MODE")
    os.environ["TALOS_TRANSFER_MODE"] = mode
    try:
        yield
    finally:
        if before is None:
            del os.environ["TALOS_TRANSFER_MODE"]
        else:
            os.environ["TALOS_TRANSFER_MODE"] = before


def timed(operation):
    start = time.perf_counter()
    result = operation()
    return result, (time.perf_counter() - start) * 1000


def summarize(first: str, second: str, samples: dict[str, list[float]]) -> dict:
    ratios = [b / a for a, b in zip(samples[first], samples[second], strict=True)]
    rng = random.Random(SEED)
    medians = sorted(
        statistics.median(rng.choices(ratios, k=len(ratios))) for _ in range(RESAMPLES)
    )
    edge = RESAMPLES // 40
    return {
        "pairs": len(ratios),
        "median_ms": {arm: round(statistics.median(samples[arm]), 2) for arm in (first, second)},
        "ratio": round(statistics.median(ratios), 3),
        "interval_95": [round(medians[edge], 3), round(medians[-edge - 1], 3)],
        "samples_ms": {arm: [round(value, 2) for value in samples[arm]] for arm in samples},
    }


def fill(directory: Path, files: int, size: int, rng: random.Random) -> None:
    directory.mkdir(parents=True, exist_ok=True)
    for index in range(files):
        (directory / f"f{index:04}.bin").write_bytes(rng.randbytes(size))


def compare_fetch(root: Path, pairs: int, files: int, size: int) -> dict:
    arms = ("legacy", "batch")
    samples, requests = {arm: [] for arm in arms}, {arm: set() for arm in arms}
    with serving(root / "server") as (info, client, seen), credentials(info):
        server = TalosRepository.open(root / "server/data/repos/wing")
        fill(server.root / "parts", files, size, random.Random(SEED))
        server.add(["."])
        server.commit("base")
        peers = {}
        for arm in arms:
            with transfer_mode(arm):
                url = info["origin"] + "/wing"
                peers[arm], _ = clone_remote(url, root / arm, s3_client=client)
        for number in range(pairs + 1):
            (server.root / "parts/f0000.bin").write_bytes(b"edit %06d\n" % number)
            server.add(["parts/f0000.bin"])
            tip = server.commit(f"edit {number}")
            reports = {}
            for arm in arms if number % 2 else reversed(arms):
                seen.clear()
                with transfer_mode(arm):
                    result, elapsed = timed(
                        lambda repo=peers[arm]: fetch_remote(
                            repo, "origin", branch=BRANCH, s3_client=client
                        )
                    )
                reports[arm] = result["reports"][0]
                if number:
                    samples[arm].append(elapsed)
                    requests[arm].add(len(seen))
            if reports["legacy"] != reports["batch"]:
                raise RuntimeError("Transfer reports differ between modes.")
            if any(peer.get_ref(TRACKING) != tip for peer in peers.values()):
                raise RuntimeError("A fetch did not reach the published tip.")
    return summarize(*arms, samples) | {
        "requests": {arm: sorted(counts) for arm, counts in requests.items()}
    }


def compare_push(root: Path, switch: str, pairs: int, files: int, size: int) -> dict:
    arms = ("off", "on")
    first, again = {arm: [] for arm in arms}, {arm: [] for arm in arms}
    rng = random.Random(SEED)
    with (
        serving(root / "off") as (off, off_client, _),
        serving(root / "on", switch) as (on, on_client, _),
        credentials(off, on),
        transfer_mode("batch"),
    ):
        clients = {"off": off_client, "on": on_client}
        repo = TalosRepository.init(root / "client")
        for arm, info in (("off", off), ("on", on)):
            repo.remote_add(arm, info["origin"] + "/wing")
        for number in range(pairs + 1):
            fill(repo.root / f"push{number}", files, size, rng)
            repo.add([f"push{number}"])
            repo.commit(f"push {number}")
            reports = {}
            for arm in arms if number % 2 else reversed(arms):

                def push(arm=arm):
                    return push_remote(repo, arm, branch=BRANCH, s3_client=clients[arm])

                report, elapsed = timed(push)
                _, repeated = timed(push)
                reports[arm] = {key: value for key, value in report.items() if key != "remote"}
                if number:
                    first[arm].append(elapsed)
                    again[arm].append(repeated)
            if reports["off"] != reports["on"]:
                raise RuntimeError("Transfer reports differ between servers.")
        for arm, info in (("off", off), ("on", on)):
            copy, _ = clone_remote(
                info["origin"] + "/wing", root / f"check-{arm}", s3_client=clients[arm]
            )
            for path in repo.root.glob("push*/*.bin"):
                if (copy.root / path.relative_to(repo.root)).read_bytes() != path.read_bytes():
                    raise RuntimeError(f"The {arm} server restored different bytes.")
    return {"push": summarize(*arms, first), "repeat_push": summarize(*arms, again)}


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(prog="hosted_pairs")
    parser.add_argument("comparison", choices=["fetch", "group", "preflight"])
    parser.add_argument("--pairs", type=int, default=30)
    parser.add_argument("--files", type=int, default=64)
    parser.add_argument("--size", type=int, default=16384)
    parser.add_argument("--root", type=Path, required=True, help="Existing directory to measure on")
    options = parser.parse_args(argv)
    if min(options.pairs, options.files, options.size) < 1:
        parser.error("pairs, files and size must be positive")
    scratch = Path(tempfile.mkdtemp(prefix="hosted-pairs-", dir=options.root))
    shape = options.pairs, options.files, options.size
    try:
        if options.comparison == "fetch":
            result = compare_fetch(scratch, *shape)
        else:
            result = compare_push(scratch, options.comparison, *shape)
    finally:
        shutil.rmtree(scratch)
    print(json.dumps({"comparison": options.comparison, "shape": shape} | result))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
