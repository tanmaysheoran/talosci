"""Integration tests for M6: folder inputs (cache keys & lineage), openfoam_case step detection, and case studies."""

from __future__ import annotations

import io
import zipfile
from pathlib import Path

import pytest
from fastapi.testclient import TestClient
from talos_ci import TalosRepository
from talos_ci.pipeline.runner import run_pipeline
from talos_ci.pipeline.schema import PipelineConfig, ProjectConfig, StageConfig
from talos_ci.server import ServerSettings, create_app
from talos_ci.workers.openfoam_case import detect_case_steps

WRITE = {"X-Talos-Request": "1"}

CONTROL_DICT = """FoamFile
{
    version     2.0;
    format      ascii;
    class       dictionary;
    object      controlDict;
}
application     simpleFoam;
startFrom       startTime;
startTime       0;
stopAt          endTime;
endTime         250;
deltaT          1;
functions
{
    forceCoeffs
    {
        type forceCoeffs;
    }
    residuals
    {
        type solverInfo;
    }
}
"""

U_DICT = """FoamFile
{
    version 2.0;
    format ascii;
    class volVectorField;
    object U;
}
internalField uniform (20 0 0);
boundaryField
{
    inlet { type fixedValue; value uniform (20 0 0); }
    outlet { type zeroGradient; }
    wing { type noSlip; }
}
"""


def _write_sample_case(case_dir: Path, *, with_allrun: bool = False, with_decomp: bool = False) -> None:
    (case_dir / "0.orig").mkdir(parents=True, exist_ok=True)
    (case_dir / "system").mkdir(parents=True, exist_ok=True)
    (case_dir / "0.orig" / "U").write_text(U_DICT, encoding="utf-8")
    (case_dir / "system" / "controlDict").write_text(CONTROL_DICT, encoding="utf-8")
    (case_dir / "system" / "blockMeshDict").write_text("scale 1;\n", encoding="utf-8")
    (case_dir / "system" / "snappyHexMeshDict").write_text("castellatedMesh true;\n", encoding="utf-8")
    if with_decomp:
        (case_dir / "system" / "decomposeParDict").write_text("numberOfSubdomains 4;\n", encoding="utf-8")
    if with_allrun:
        (case_dir / "Allrun").write_text("#!/bin/sh\r\nblockMesh\r\nsimpleFoam\r\n", encoding="utf-8")


def test_detect_case_steps_allrun_parallel_and_solver_validation(tmp_path: Path) -> None:
    # 1. Standard case without Allrun
    c1 = tmp_path / "case1"
    _write_sample_case(c1, with_allrun=False, with_decomp=True)
    steps, meta = detect_case_steps(c1, n_procs=4)
    assert [cmd for _, cmd in steps] == [
        "cp -r 0.orig 0",
        "blockMesh",
        "snappyHexMesh -overwrite",
        "checkMesh",
        "decomposePar -force",
        "mpirun -np 4 simpleFoam -parallel",
        "reconstructPar",
    ]
    assert meta["solver"] == "simpleFoam"
    assert meta["end_time"] == 250
    assert set(meta["patches"]) == {"inlet", "outlet", "wing"}
    assert set(meta["function_objects"]) == {"forceCoeffs", "residuals"}

    # 2. Case with Allrun runs bash ./Allrun regardless of file mode
    c2 = tmp_path / "case2"
    _write_sample_case(c2, with_allrun=True)
    steps2, meta2 = detect_case_steps(c2, n_procs=2)
    assert [cmd for _, cmd in steps2] == ["bash ./Allrun"]
    assert meta2["has_allrun"] is True

    # 3. Malicious solver injection rejected
    c3 = tmp_path / "case3"
    _write_sample_case(c3, with_allrun=False)
    (c3 / "system" / "controlDict").write_text("application simpleFoam && rm -rf /;\n", encoding="utf-8")
    with pytest.raises(ValueError, match="Invalid or unsafe"):
        detect_case_steps(c3)


def test_folder_input_cache_keys_and_lineage(tmp_path: Path) -> None:
    repo = TalosRepository.init(tmp_path / "repo")
    case_dir = repo.root / "cases" / "motorbike"
    _write_sample_case(case_dir)

    cfg = PipelineConfig(
        version=1,
        project=ProjectConfig(name="of-case-test"),
        profiles={"cfd": {}},
        stages={
            "cfd_case": StageConfig(
                worker="openfoam_case",
                inputs={"case": "cases/motorbike/"},  # trailing slash allowed
                params={"dry_run": True},
                outputs={
                    "summary": "results/openfoam/motorbike/summary.json",
                    "residuals": "results/openfoam/motorbike/residuals.json",
                    "log": "results/openfoam/motorbike/run.log",
                },
            )
        },
    )

    rep1 = run_pipeline(repo, profile="cfd", config=cfg, commit_message="Run 1")
    assert rep1.cache_misses == 1
    assert rep1.cache_hits == 0

    # Check recorded derivation inputs include both manifest AND individual folder files
    derivs = repo.list_all_derivations()
    assert len(derivs) == 1
    inputs_map = derivs[0]["derivation"]["inputs"]
    assert "case" in inputs_map
    assert "case/system/controlDict" in inputs_map
    assert "case/0.orig/U" in inputs_map

    # Re-running with unchanged folder -> 100% cache hit!
    rep2 = run_pipeline(repo, profile="cfd", config=cfg)
    assert rep2.cache_hits == 1
    assert rep2.cache_misses == 0

    # Modifying a single file inside the folder invalidates the folder manifest cache key!
    (case_dir / "system" / "controlDict").write_text(
        CONTROL_DICT.replace("endTime         250;", "endTime         300;"),
        encoding="utf-8",
    )
    rep3 = run_pipeline(repo, profile="cfd", config=cfg)
    assert rep3.cache_misses == 1
    assert rep3.cache_hits == 0


def test_openfoam_case_zip_upload_summary_and_dry_run_study(tmp_path: Path) -> None:
    app = create_app(ServerSettings(data_dir=tmp_path / "data"))
    with TestClient(app, base_url="https://talos.test") as client:
        assert client.post("/api/projects", json={"name": "of-repo"}, headers=WRITE).status_code == 201

        buf = io.BytesIO()
        with zipfile.ZipFile(buf, "w") as zf:
            zf.writestr("motorbike/system/controlDict", CONTROL_DICT)
            zf.writestr("motorbike/system/blockMeshDict", "scale 1;\n")
            zf.writestr("motorbike/0/U", U_DICT)

        up = client.post(
            "/api/repos/of-repo/uploads",
            data={"branch": "main", "message": "Upload tutorial case", "extract_zip": "true"},
            files=[("files[]", ("motorbike.zip", buf.getvalue(), "application/zip"))],
            headers=WRITE,
        )
        assert up.status_code == 201, up.text

        # Case summary endpoint parses controlDict, 0/U patches, dicts, and steps
        summary = client.get("/api/repos/of-repo/models/case-summary", params={"rev": "main", "path": "motorbike"})
        assert summary.status_code == 200, summary.text
        data = summary.json()
        assert data["solver"] == "simpleFoam"
        assert data["end_time"] == 250
        assert set(data["patches"]) == {"inlet", "outlet", "wing"}
        assert data["dicts"]["blockMeshDict"] is True
        assert "blockMesh" in data["steps"]

        # Dry-run openfoam_case study succeeds and commits results to study/* branch
        started = client.post(
            "/api/repos/of-repo/studies",
            json={
                "rev": "main",
                "study": {"kind": "openfoam_case", "path": "motorbike", "dry_run": True},
                "commit": {},
            },
            headers=WRITE,
        )
        assert started.status_code == 202, started.text
        run_id = started.json()["id"]
        with client.websocket_connect(f"/ws/repos/of-repo/runs/{run_id}") as ws:
            while True:
                ev = ws.receive_json()
                if ev["type"] in {"done", "error"}:
                    break
        assert ev["type"] == "done", ev
