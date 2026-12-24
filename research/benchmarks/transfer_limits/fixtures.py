from __future__ import annotations

import random
from pathlib import Path

from talos_ci import TalosRepository, blake3_hex

PAYLOAD = b"output held only by a derivation"
SEED = 20261224


def _result(repo: TalosRepository) -> str:
    output = repo.ingest_bytes("result.bin", PAYLOAD)["artifact_id"]
    return repo.record_derivation(
        {
            "type": "derivation",
            "derivation_key": blake3_hex(b"transfer-lab:v1"),
            "stage": "solve",
            "profile": "fast",
            "inputs": {},
            "params": {},
            "solver": {"name": "fixture", "version": "1", "digest": "fixture"},
            "outputs": {"result": output},
            "metrics": {},
            "compute": {
                "wall_seconds": 0.0,
                "cpu_core_hours": 0.0,
                "peak_ram_mb": 0,
                "mesh_cells": 0,
                "atr_units": 0.0,
            },
            "actor": {"type": "ci", "id": "fixture"},
            "created_at": "2026-12-24T00:00:00Z",
        }
    )


def history(path: Path, *, branching: bool) -> tuple[TalosRepository, list[str]]:
    path.mkdir(mode=0o700)
    repo = TalosRepository.init(path)
    rng = random.Random(SEED)
    for i in range(64):
        (path / f"file-{i}").write_bytes(rng.randbytes(16384))
    repo.add(["."])
    revisions = [repo.commit("initial")]
    if branching:
        repo.branch_create("side")
    for i in range(47 if branching else 3):
        (path / "file-7").write_text(f"changed {i}")
        repo.add(["file-7"])
        revisions.append(repo.commit("edit"))
    if branching:
        repo.checkout("side")
        (path / "side.bin").write_bytes(b"side branch payload")
        repo.add(["side.bin"], lazy=True)
        revisions.append(repo.commit("side"))
        repo.checkout("main")
        merge = repo.merge("side")["snapshot_id"]
        if set(repo.get_snapshot(merge)["snapshot"]["parents"]) != set(revisions[-2:]):
            raise ValueError("The merge must retain both parents")
        revisions.append(merge)
        revisions.append(repo.commit("record result", derivations=[_result(repo)]))
    return repo, revisions


def check_history(repo: TalosRepository, revisions: list[str], inventory: dict) -> None:
    if repo.get_ref("refs/heads/main") != revisions[-1] or not repo.audit_verify()["valid"]:
        raise ValueError("The tip or audit chain changed")
    if set(inventory["snapshots"]) != set(revisions):
        raise ValueError("Incomplete history")
    rng = random.Random(SEED)
    for i in range(64):
        if repo.read_snapshot_file(revisions[0], f"file-{i}") != rng.randbytes(16384):
            raise ValueError("Initial bytes changed")
    branching = len(revisions) == 51
    for i, tip in enumerate(revisions[1:-3] if branching else revisions[1:]):
        if repo.read_snapshot_file(tip, "file-7") != f"changed {i}".encode():
            raise ValueError("Edit did not survive")
    if branching:
        tip = revisions[-1]
        if (
            not inventory["lazy_chunks"]
            or repo.read_snapshot_file(tip, "side.bin") != b"side branch payload"
        ):
            raise ValueError("Missing side branch payload")
        (derivation,) = repo.snapshot_derivations(tip)
        output = derivation["derivation"]["outputs"]["result"]
        if output not in inventory["objects"] or repo.read_artifact(output) != PAYLOAD:
            raise ValueError("Missing derivation output")
