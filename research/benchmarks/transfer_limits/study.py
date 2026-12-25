from __future__ import annotations

import hashlib
import json
import os
import sys
import tempfile
import time
from functools import partial
from pathlib import Path
from unittest.mock import patch

from talos_ci import TalosRepository, _native
from talos_ci.server.publication import verified_inventory

from .fixtures import SEED, check_history, history
from .generation import matches, seal


def verified_frames(repo, inventory):
    for kind in ("chunk", "layout", "object"):
        keys = inventory[kind + "s"]
        for start in range(0, len(keys), 1024):
            group = keys[start : start + 1024]
            lengths = repo._native._stored_lengths(kind, group)
            for key, length in zip(group, lengths, strict=True):
                if length is None:
                    raise ValueError(f"Missing {kind}")
                yield kind, key, repo._native._export_verified_blob(kind, key, length)


def confirm_members(repo, inventory):
    for kind in ("chunk", "layout", "object"):
        repo._confirm_raw_blobs(kind, inventory[kind + "s"])


def confirmed_inventory(repo, target):
    inventory = verified_inventory(repo, target)
    confirm_members(repo, inventory)
    return inventory


def build(repo, target, generation):
    inventory = confirmed_inventory(repo, target)
    index, anchor = seal(generation, inventory, verified_frames(repo, inventory))
    return inventory, index, anchor


def measure(operation):
    started = time.perf_counter_ns()
    cpu = time.process_time_ns()
    result = operation()
    return result, {
        "wall_ns": time.perf_counter_ns() - started,
        "cpu_ns": time.process_time_ns() - cpu,
    }


def revalidate(repo, target, generation, index, anchor):
    current, _, current_anchor = build(repo, target, generation)
    if current_anchor != anchor or not matches(index, anchor, generation, current):
        raise ValueError("Stored generation changed")
    return current


def sample(repo, target, generation, inventory, index, anchor, *, reverse):
    arms = [
        ("preflight", partial(confirmed_inventory, repo, target)),
        ("revalidate", partial(revalidate, repo, target, generation, index, anchor)),
    ]
    if reverse:
        arms.reverse()
    row = {"order": [name for name, _ in arms]}
    for arm, operation in arms:
        current, row[arm] = measure(operation)
        if current != inventory:
            raise ValueError("The two checks covered different graphs")
    hit, row["lookup_only"] = measure(lambda: matches(index, anchor, generation, inventory))
    if not hit:
        raise ValueError("Model refused a valid generation")
    _, row["confirm_only"] = measure(partial(confirm_members, repo, inventory))
    return row


def emit(**values):
    print(json.dumps(values, allow_nan=False), flush=True)


def exercise(branching: bool, blocks: int):
    import resource

    with tempfile.TemporaryDirectory(prefix="talos-proof-") as folder:
        root = Path(folder)
        with patch.dict(os.environ, {"TALOS_CONFIG_DIR": str(root / "config")}):
            repo, revisions = history(root / "repo", branching=branching)
            tip = revisions[-1]
            generation = f"lab:{tip}:1"
            initial, setup = measure(partial(build, repo, tip, generation))
            inventory, index, anchor = initial
            check_history(repo, revisions, inventory)
            frame_bytes = sum(len(frame) for _, _, frame in verified_frames(repo, inventory))
            emit(
                event="setup",
                tip=tip,
                setup=setup,
                anchor=anchor,
                index_bytes=len(index),
                frame_bytes=frame_bytes,
                counts={k: len(v) for k, v in inventory.items() if isinstance(v, list)},
            )
            for block in range(blocks):
                row = sample(repo, tip, generation, inventory, index, anchor, reverse=block % 2)
                emit(event="pair", tip=tip, block=block, **row)
            del repo
            reopened, opening = measure(partial(TalosRepository.open, root / "repo"))
            stale = matches(index, anchor, generation + ":next", inventory)
            interrupted = matches(index[:-1], anchor, generation, inventory)
            if stale or interrupted:
                raise ValueError("An invalid catalog was accepted")
            rebuilt, recovery = measure(lambda: build(reopened, tip, generation))
            if rebuilt != initial:
                raise ValueError("Reopening changed the checked index")
            check_history(reopened, revisions, inventory)
            emit(
                event="verified",
                tip=tip,
                reopen=opening,
                rebuild=recovery,
                process_peak_kib=resource.getrusage(resource.RUSAGE_SELF).ru_maxrss,
            )


def main():
    if sys.platform != "linux":
        raise SystemExit("The lab reports peak resident memory in Linux KiB.")
    blocks = 10
    emit(
        event="plan",
        seed=SEED,
        blocks=blocks,
        lengths=[4, 51],
        native_sha256=hashlib.sha256(Path(_native.__file__).read_bytes()).hexdigest(),
    )
    for branching in (False, True):
        exercise(branching, blocks)


if __name__ == "__main__":
    main()
