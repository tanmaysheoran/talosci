import json
import random
import ssl
import sys
import time
from pathlib import Path

import httpx
import talos_ci.remote.http as remote_http
from talos_ci import TalosRepository
from talos_ci.remote import clone_remote, push_remote

COUNTERS = [
    f"{kind}s_{outcome}"
    for kind in ("chunk", "layout", "object")
    for outcome in ("transferred", "skipped")
]


def edit(repo: TalosRepository, path: str, data: bytes, message: str) -> str:
    (repo.root / path).write_bytes(data)
    repo.add([path])
    return repo.commit(message)


def build(repo: TalosRepository, shape: dict, rng: random.Random) -> None:
    files = [f"parts/f{index:04}.bin" for index in range(shape["files"])]
    (repo.root / "parts").mkdir()
    for path in files:
        (repo.root / path).write_bytes(rng.randbytes(shape["size"]))
    repo.add(files)
    repo.commit("base")
    lanes = [f"lane{index}" for index in range(shape["branches"])]
    for lane in lanes:
        repo.branch_create(lane)
    done = 0
    while done < shape["commits"]:
        for index, lane in enumerate(lanes):
            repo.checkout(lane)
            for _ in range(3):
                path = files[index + len(lanes) * rng.randrange(len(files) // len(lanes))]
                edit(repo, path, rng.randbytes(shape["size"]), f"edit {done}")
                done += 1
        for lane in lanes[1:]:
            repo.checkout(lanes[0])
            repo.merge(lane)
            repo.checkout(lane)
            repo.merge(lanes[0])
    repo.checkout("main")
    repo.merge(lanes[0])


def seed(root: Path, shape: dict) -> None:
    build(TalosRepository.init(root), shape, random.Random(shape["commits"]))


def main() -> None:
    root, number, shape = Path(sys.argv[1]), sys.argv[2], json.loads(sys.argv[3])
    if number == "seed":
        seed(root, shape)
        return
    number, info = int(number), json.loads(sys.argv[4])
    remote_http.credentials = lambda *_: {info["origin"]: info["token"]}
    url, rng = info["origin"] + "/wing", random.Random(number)
    context = ssl.create_default_context(cafile=info["cert"])
    with httpx.Client(verify=context, trust_env=False, timeout=120) as client:
        if number == 0:
            repo = TalosRepository.open(root / "writer0")
            repo.remote_add("origin", url)
            push_remote(repo, "origin", branch="main", s3_client=client)
        else:
            repo, _ = clone_remote(url, root / f"writer{number}", s3_client=client)
        branch = f"writer/{number}"
        repo.branch_create(branch)
        repo.checkout(branch)
        snapshots = len(repo.collect_sync_inventory("HEAD")["snapshots"])
        print(json.dumps({"snapshots": snapshots}), flush=True)
        for line in sys.stdin:
            action = line.strip()
            if action == "commit":
                tip = edit(repo, "parts/f0000.bin", rng.randbytes(shape["size"]), "edit")
                print(json.dumps({"tip": tip}), flush=True)
                continue
            start = time.perf_counter()
            report = push_remote(repo, "origin", branch=branch, s3_client=client)
            elapsed = (time.perf_counter() - start) * 1000
            counts = {name: report[name] for name in COUNTERS}
            print(json.dumps({"ms": elapsed, "counters": counts}), flush=True)


if __name__ == "__main__":
    main()
