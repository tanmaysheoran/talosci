from __future__ import annotations

import random
from pathlib import Path

from .corpus import BlobStore, attributes, finish
from .trees import ATTRIBUTES, EXECUTABLE, REGULAR

SEED = 20261223
SHAPES = {
    "smoke": {"large": 1 << 20, "medium": 256 << 10, "small": 12},
    "medium": {"large": 24 << 20, "medium": 2 << 20, "small": 400},
}
FIXTURES = tuple(SHAPES)


def fixture_spec(name: str) -> dict:
    return {
        "title": f"Synthetic {name} history",
        "kind": "synthetic",
        "license": "generated",
        "source_url": None,
        "lfs_extensions": ["bin"],
        "subset": ["models/"],
    }


def _change(data: bytes, rng: random.Random) -> bytes:
    offset = len(data) // 2
    return data[:offset] + rng.randbytes(4096) + data[offset + 4096 :]


def build_fixture(name: str, store: BlobStore, staging: Path) -> dict:
    shape, spec = SHAPES[name], fixture_spec(name)
    rng = random.Random(f"{SEED}-{name}")

    def blob(data: bytes, mode: str = REGULAR) -> dict:
        return store.add_bytes(data, mode)

    script = b"#!/bin/sh\nexit 0\n"
    body = rng.randbytes(shape["large"])
    small = {
        f"cases/{index % 16:02d}/case-{index:04d}.txt": blob(
            f"case {index}\n".encode() + rng.randbytes(rng.randrange(512, 6000)).hex().encode()
        )
        for index in range(shape["small"])
    }
    first = {
        ATTRIBUTES: blob(attributes(spec)),
        "models/a.bin": blob(body),
        "models/b.bin": blob(rng.randbytes(shape["medium"])),
        "models/copy of a.bin": blob(body),
        "other/c.bin": blob(rng.randbytes(shape["medium"] // 2)),
        "runs/field.bin": blob(body[: shape["large"] // 2] + rng.randbytes(shape["medium"])),
        "scripts/run.sh": blob(script, EXECUTABLE),
        "settings.yaml": blob(b"velocity: 30\nangle: 8\n"),
        **small,
    }
    second = {
        **first,
        "models/a.bin": blob(_change(body, rng)),
        "settings.yaml": blob(b"velocity: 32\nangle: 8\n"),
    }
    added = blob(rng.randbytes(shape["medium"]))
    side = {**first, "models/d.bin": added}
    merged = {**second, "models/d.bin": added}
    last = {path: entry for path, entry in merged.items() if path != "models/b.bin"}
    last["scripts/run.sh"] = blob(script, REGULAR)
    last["cases/00/case-0000.txt"] = blob(b"case 0 revised\n")
    unrelated = {**first, "review/plan.txt": blob(b"unmerged review branch\n")}
    lazy = ["runs/field.bin"]
    revisions = [
        {"label": "base", "files": first, "lazy": lazy},
        {"label": "edit", "files": second, "lazy": []},
        {"label": "merge", "files": merged, "lazy": []},
        {"label": "delete-and-mode", "files": last, "lazy": []},
    ]
    topology = {
        "merge": {"branch": "side", "base": 1, "revision": 3, "files": side},
        "unrelated": {"branch": "unrelated", "base": 1, "files": unrelated},
    }
    return finish(name, "fixture", spec, revisions, staging, topology=topology)
