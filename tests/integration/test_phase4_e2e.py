"""Phase 4 end-to-end integration tests:
- Tamper-evident BLAKE3 hash-chained FIA ATR Audit Ledger
- LocalFsRemote & AWS SigV4 S3/R2/MinIO deduplicated CAS push / pull / clone + --offline guard
- Dockerized OpenFOAM case generation, checkMesh quality gate, simpleFoam residual & forceCoeffs parsers
- Self-contained printable HTML/PDF Formula Student Design Event evidence pack
"""

from __future__ import annotations

import hashlib
import shutil
import sqlite3
from pathlib import Path

import httpx
import pytest
import yaml
from talos_ci import TalosRepository, run_pipeline
from talos_ci.mcp_server import TalosMcpService
from talos_ci.remote import clone_remote, pull_remote, push_remote
from talos_ci.report import generate_fsae_design_html
from talos_ci.workers import WorkerContext
from talos_ci.workers.aero_openfoam import (
    generate_openfoam_case,
    parse_checkmesh_output,
    parse_force_coeffs,
    parse_simplefoam_residuals,
    run_openfoam_worker,
)

EXAMPLES_DIR = Path(__file__).resolve().parents[2] / "assets" / "examples"


def _seed_fsae_repo(tmp_path: Path) -> TalosRepository:
    src = EXAMPLES_DIR / "fsae-rear-wing"
    repo = TalosRepository.init(tmp_path)
    for item in src.rglob("*"):
        if item.is_file():
            dest = tmp_path / item.relative_to(src)
            dest.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(item, dest)
    return repo


def test_audit_ledger_hash_chain_verifies_and_detects_tampering(tmp_path: Path) -> None:
    repo = _seed_fsae_repo(tmp_path)
    run_pipeline(
        repo,
        profile="fast",
        actor_type="human",
        actor_id="lead-aero",
        commit_message="baseline fsae wing",
    )

    svc = TalosMcpService(repo.root)
    svc.propose_sweep(
        base_ref="main",
        branch_prefix="agent/audit-test",
        param_overrides_list=[{"params/wing.yaml": {"flap.aoa_deg": 24.0}}],
        profile="fast",
    )

    v = repo.audit_verify()
    assert v["valid"] is True
    assert v["total_events"] >= 10
    assert len(v["head_hash"]) == 64

    summary = repo.audit_summary()
    assert summary["verification"]["valid"] is True
    assert summary["by_actor"]["human"]["derivations"] == 4
    assert summary["by_actor"]["agent"]["derivations"] >= 4
    assert summary["total_atr_units"] > 0.0

    # Tamper directly with `.talos/audit/ledger.sqlite` and prove detection!
    ledger_db = repo.root / ".talos" / "audit" / "ledger.sqlite"
    with sqlite3.connect(ledger_db) as conn:
        conn.execute("UPDATE audit_events SET atr_units = 0.0 WHERE seq = 2")
        conn.commit()

    v_corrupt = repo.audit_verify()
    assert v_corrupt["valid"] is False
    assert v_corrupt["first_corrupt_seq"] == 2
    assert "mismatch" in (v_corrupt["error"] or "")


def test_local_fs_remote_push_deduplication_pull_and_clone(tmp_path: Path) -> None:
    src_dir = tmp_path / "src_repo"
    remote_dir = tmp_path / "nas_remote"
    clone_dir = tmp_path / "cloned_repo"

    repo = _seed_fsae_repo(src_dir)
    run_pipeline(repo, profile="fast", commit_message="baseline on main")

    repo.remote_add("origin", f"file://{remote_dir}")
    assert "origin" in repo.remote_list()

    p1 = push_remote(repo, "origin", branch="main")
    assert p1["direction"] == "push"
    assert p1["chunks_transferred"] > 0
    assert p1["chunks_skipped"] == 0

    # Create a branch modifying ONLY vehicle tire mu (wing STL & aero chunks stay 100% identical!)
    repo.branch_create("feat/tire-grip")
    repo.checkout("feat/tire-grip")
    veh_path = src_dir / "params" / "vehicle.yaml"
    veh = yaml.safe_load(veh_path.read_text())
    veh["tires"]["mu0"] = 1.72
    veh_path.write_text(yaml.safe_dump(veh, sort_keys=False))
    run_pipeline(repo, profile="fast", commit_message="feat: higher tire grip")

    p2 = push_remote(repo, "origin", branch="feat/tire-grip")
    # Unchanged wing mesh-cells-v1 & aero chunks must be skipped on the 2nd push!
    assert p2["chunks_skipped"] > 0
    assert p2["bytes_deduplicated"] > 0

    # Clone `main` into a fresh workspace, then pull `feat/tire-grip`
    cloned, cl_rep = clone_remote(f"file://{remote_dir}", clone_dir, branch="main")
    assert cl_rep["snapshot_id"] == p1["snapshot_id"]
    assert (clone_dir / "build" / "rear_wing.stl").is_file()

    pull_rep = pull_remote(cloned, "origin", branch="feat/tire-grip")
    assert pull_rep["snapshot_id"] == p2["snapshot_id"]
    assert pull_rep["chunks_skipped"] > 0

    diff = cloned.diff("main", "feat/tire-grip")
    assert any(f["path"] == "params/vehicle.yaml" for f in diff["files"])


def test_s3_sigv4_remote_sync_and_offline_mode_guard(tmp_path: Path) -> None:
    src_dir = tmp_path / "s3_src"
    clone_dir = tmp_path / "s3_clone"

    repo = _seed_fsae_repo(src_dir)
    run_pipeline(repo, profile="fast", commit_message="s3 baseline")

    # In-memory mock S3/MinIO server verifying real AWS SigV4 Authorization headers!
    store: dict[str, bytes] = {}
    sigv4_verified_count = 0

    def s3_handler(request: httpx.Request) -> httpx.Response:
        nonlocal sigv4_verified_count
        auth = request.headers.get("Authorization", "")
        assert auth.startswith("AWS4-HMAC-SHA256 Credential=")
        assert "/us-east-1/s3/aws4_request" in auth
        payload = request.content or b""
        assert request.headers.get("x-amz-content-sha256") == hashlib.sha256(payload).hexdigest()
        sigv4_verified_count += 1

        key = request.url.path.lstrip("/")
        if request.method == "HEAD":
            return httpx.Response(200 if key in store else 404)
        if request.method == "PUT":
            store[key] = payload
            return httpx.Response(200)
        if request.method == "GET":
            if key not in store:
                return httpx.Response(404)
            return httpx.Response(200, content=store[key])
        return httpx.Response(405)

    client = httpx.Client(transport=httpx.MockTransport(s3_handler))

    repo.remote_add(
        "r2",
        "s3://talos-bucket/fsae-2026",
        endpoint="http://minio.local:9000",
        region="us-east-1",
    )
    p1 = push_remote(repo, "r2", branch="main", s3_client=client)
    assert p1["chunks_transferred"] > 0
    assert sigv4_verified_count > 5

    # Second identical push skips 100% of chunks & objects via HEAD dedup
    p2 = push_remote(repo, "r2", branch="main", s3_client=client)
    assert p2["chunks_transferred"] == 0
    assert p2["chunks_skipped"] == p1["chunks_transferred"]

    # Clone directly from s3:// into a fresh workspace
    _cloned, cl_rep = clone_remote(
        "s3://talos-bucket/fsae-2026",
        clone_dir,
        branch="main",
        endpoint="http://minio.local:9000",
        region="us-east-1",
        s3_client=client,
    )
    assert cl_rep["snapshot_id"] == p1["snapshot_id"]
    assert (clone_dir / "build" / "rear_wing.stl").read_bytes() == (
        src_dir / "build" / "rear_wing.stl"
    ).read_bytes()

    # Air-gapped `--offline` repository MUST hard-block s3:// network remotes!
    offline_dir = tmp_path / "offline_repo"
    off_repo = TalosRepository.init(offline_dir, offline=True)
    off_repo.remote_add("r2", "s3://talos-bucket/fsae-2026", endpoint="http://minio.local:9000")
    with pytest.raises(RuntimeError, match="offline mode active"):
        push_remote(off_repo, "r2", branch="main", s3_client=client)


def test_openfoam_case_generation_parsers_and_dry_run_worker(tmp_path: Path) -> None:
    repo = _seed_fsae_repo(tmp_path)
    run_pipeline(repo, profile="fast", commit_message="gen stl for openfoam")
    stl_path = tmp_path / "build" / "rear_wing.stl"
    assert stl_path.is_file()

    # 1. Full OpenFOAM v2406 case generation
    case_dir = tmp_path / "foam_case"
    meta = generate_openfoam_case(stl_path, case_dir, {"freestream_ms": 40.0, "max_iterations": 600})
    assert meta["turbulence_model"] == "kOmegaSST"
    assert meta["chord_m"] > 0.1
    assert meta["span_m"] > 0.5
    for rel in [
        "0/U",
        "0/p",
        "0/k",
        "0/omega",
        "0/nut",
        "constant/transportProperties",
        "constant/turbulenceProperties",
        "constant/triSurface/wing.stl",
        "system/blockMeshDict",
        "system/snappyHexMeshDict",
        "system/surfaceFeatureExtractDict",
        "system/controlDict",
        "system/fvSchemes",
        "system/fvSolution",
        "system/decomposeParDict",
    ]:
        assert (case_dir / rel).is_file(), f"Missing generated OpenFOAM file: {rel}"
    assert "forceCoeffs" in (case_dir / "system" / "controlDict").read_text()

    # 2. checkMesh quality parser & pre-solve gate
    good_checkmesh = """
    Mesh stats
        points:           184320
        cells:            152400
    Checking geometry...
        Mesh non-orthogonality Max: 44.21 average: 6.12
        Max skewness = 1.92 OK.
    Mesh OK.
    """
    m_good = parse_checkmesh_output(good_checkmesh)
    assert m_good.cells == 152400
    assert m_good.quality_violations() == []

    bad_checkmesh = """
        cells:            98000
        Mesh non-orthogonality Max: 72.5 average: 11.4
        Max skewness = 4.85
    Failed 2 mesh checks.
    """
    m_bad = parse_checkmesh_output(bad_checkmesh)
    viols = m_bad.quality_violations()
    assert len(viols) == 3

    # 3. simpleFoam residual parser + forceCoeffs parser
    foam_log = """
    Time = 1
    GAMG:  Solving for p, Initial residual = 0.451, Final residual = 0.004, No Iterations 12
    smoothSolver:  Solving for Ux, Initial residual = 0.123, Final residual = 0.006, No Iterations 3
    Time = 400
    GAMG:  Solving for p, Initial residual = 4.2e-05, Final residual = 3.1e-06, No Iterations 6
    smoothSolver:  Solving for Ux, Initial residual = 1.8e-05, Final residual = 9.0e-07, No Iterations 2
    """
    hist = parse_simplefoam_residuals(foam_log)
    assert len(hist) == 2
    assert hist[-1]["iteration"] == 400.0
    assert hist[-1]["p"] < 1e-4

    coeff_file = tmp_path / "coefficient.dat"
    lines = ["# Time Cd Cs Cl CmRoll CmPitch CmYaw"]
    for t in range(350, 401):
        lines.append(f"{t} 0.4120 0.001 -1.8450 0.0 -0.120 0.0")
    coeff_file.write_text("\n".join(lines) + "\n")
    fc = parse_force_coeffs(coeff_file)
    assert fc["forces_converged"] is True
    assert abs(fc["cl"] - (-1.845)) < 1e-4
    assert abs(fc["cd"] - 0.412) < 1e-4
    assert fc["l_over_d"] > 4.4

    # 4. Dry-run worker execution through WorkerContext
    ctx = WorkerContext(
        repo=repo,
        repo_root=repo.root,
        stage_name="aero",
        profile="cfd",
        regulation_profile="fsae-2026",
        inputs={"mesh": stl_path},
        input_artifact_ids={},
        outputs={
            "polar": tmp_path / "build" / "cfd_polar.json",
            "residuals": tmp_path / "build" / "cfd_residuals.json",
        },
        params={"dry_run": True, "freestream_ms": 35.0},
    )
    wres = run_openfoam_worker(ctx)
    assert wres.metrics["converged"] is True
    assert wres.metrics["residual_p_final"] < 1e-4
    assert (tmp_path / "build" / "cfd_polar.json").is_file()
    assert (tmp_path / "build" / "cfd_residuals.json").is_file()


def test_printable_fsae_design_html_pack(tmp_path: Path) -> None:
    repo = _seed_fsae_repo(tmp_path)
    run_pipeline(repo, profile="fast", commit_message="baseline")

    repo.branch_create("feat/flap-pack")
    repo.checkout("feat/flap-pack")
    wing_path = tmp_path / "params" / "wing.yaml"
    wing = yaml.safe_load(wing_path.read_text())
    wing["flap"]["aoa_deg"] = float(wing["flap"]["aoa_deg"]) + 5.0
    wing_path.write_text(yaml.safe_dump(wing, sort_keys=False))
    run_pipeline(repo, profile="fast", commit_message="feat: +5 deg flap")

    doc = generate_fsae_design_html(repo, "main", "feat/flap-pack")
    assert "<!doctype html>" in doc
    assert "Formula Student / Motorsport Design Justification Pack" in doc
    assert "CHAIN VERIFIED" in doc
    assert "Print / Save PDF" in doc
    assert "<svg" in doc
    assert "fsae_autocross" in doc
