from __future__ import annotations

import json
import subprocess
import sys
from pathlib import Path

import talos_ci
from talos_ci import TalosRepository, generate_wing_stl


def _run_cli(cwd: Path, *args: str, check: bool = True) -> subprocess.CompletedProcess[str]:
    talos_bin = Path(sys.executable).parent / "talos"
    return subprocess.run(
        [str(talos_bin), *args],
        cwd=cwd,
        text=True,
        capture_output=True,
        check=check,
    )


def test_phase1_cli_end_to_end_workflow(tmp_path: Path) -> None:
    # 1. Initialize standalone .talos/ repo
    res = _run_cli(tmp_path, "init", "--offline")
    assert "Initialized Talos repository" in res.stdout
    assert (tmp_path / ".talos").is_dir()
    assert (tmp_path / ".talosignore").is_file()

    # 2. Create real 3D rear wing STL + vehicle.yaml + lazy CFD file
    (tmp_path / "cad").mkdir()
    (tmp_path / "params").mkdir()
    (tmp_path / "runs").mkdir()

    wing_v1 = generate_wing_stl(1200.0, 350.0, 12.0, 60, 24, True)
    (tmp_path / "cad" / "rear_wing.stl").write_bytes(wing_v1)
    (tmp_path / "params" / "vehicle.yaml").write_text(
        "rear_wing:\n  flap_aoa_deg: 12.0\n  slot_gap_mm: 14.0\nvehicle:\n  mass_kg: 215.0\n"
    )
    (tmp_path / "runs" / "cfd_field.vtk").write_bytes(b"\x07" * (128 * 1024))

    add_res = _run_cli(tmp_path, "add", "cad/rear_wing.stl", "params/vehicle.yaml", "--json")
    added = json.loads(add_res.stdout)
    stl_item = next(a for a in added if a["path"] == "cad/rear_wing.stl")
    assert stl_item["encoding"] == "mesh-cells-v1"
    assert stl_item["kind"] == "cad.stl"

    _run_cli(tmp_path, "add", "runs/cfd_field.vtk", "--lazy")
    commit1 = json.loads(_run_cli(tmp_path, "commit", "-m", "Baseline car", "--json").stdout)
    assert len(commit1["snapshot_id"]) == 64

    # 3. Inspect, verify, and decode reduced-resolution UI preview
    inspect = json.loads(_run_cli(tmp_path, "mesh", "inspect", "cad/rear_wing.stl", "--json").stdout)
    assert inspect["encoding"] == "mesh-cells-v1"
    assert inspect["aux_mode"] == "trivial"
    assert inspect["ord_mode"] == "identity"

    verify = json.loads(_run_cli(tmp_path, "mesh", "verify", "cad/rear_wing.stl", "--json").stdout)
    assert verify["ok"] is True

    preview_out = tmp_path / "preview.json"
    _run_cli(
        tmp_path,
        "mesh",
        "preview",
        "cad/rear_wing.stl",
        "--max-triangles",
        "400",
        "--out",
        str(preview_out),
    )
    preview = json.loads(preview_out.read_text())
    assert preview["decimated"] is True
    assert preview["preview_triangle_count"] <= 400
    assert len(preview["positions"]) == preview["vertex_count"] * 3

    # 4. Branch, lock CAD, modify wing AoA & vehicle.yaml, commit
    _run_cli(tmp_path, "branch", "exp-wing")
    _run_cli(tmp_path, "checkout", "exp-wing")
    _run_cli(tmp_path, "lock", "cad/rear_wing.stl", "-m", "flap +6 deg test")

    wing_v2 = generate_wing_stl(1200.0, 350.0, 18.0, 60, 24, True)
    (tmp_path / "cad" / "rear_wing.stl").write_bytes(wing_v2)
    (tmp_path / "params" / "vehicle.yaml").write_text(
        "rear_wing:\n  flap_aoa_deg: 18.0\n  slot_gap_mm: 14.0\nvehicle:\n  mass_kg: 215.0\n"
    )
    _run_cli(tmp_path, "add", "cad/rear_wing.stl", "params/vehicle.yaml")
    _run_cli(tmp_path, "commit", "-m", "Increase rear wing flap to 18 deg")

    # 5. Semantic YAML + 3D STL geometry diff between main and exp-wing
    diff = json.loads(_run_cli(tmp_path, "diff", "main", "exp-wing", "--json").stdout)
    assert len(diff["files"]) == 2
    yaml_f = next(f for f in diff["files"] if f["path"] == "params/vehicle.yaml")
    assert yaml_f["param_diffs"][0]["key_path"] == "rear_wing.flap_aoa_deg"
    assert yaml_f["param_diffs"][0]["pct_delta"] == 50.0

    stl_f = next(f for f in diff["files"] if f["path"] == "cad/rear_wing.stl")
    md = stl_f["mesh_diff"]
    assert md["geometry_identical"] is False
    assert md["max_dev_mm"] > 5.0
    assert md["watertight_a"] is True and md["watertight_b"] is True

    # 6. Lazy checkout of main + hydrate on demand + byte-exact verification
    _run_cli(tmp_path, "checkout", "main", "--lazy")
    assert not (tmp_path / "runs" / "cfd_field.vtk").exists()
    assert (tmp_path / "cad" / "rear_wing.stl").read_bytes() == wing_v1

    st = json.loads(_run_cli(tmp_path, "status", "--json").stdout)
    assert st["lazy_unhydrated"] == ["runs/cfd_field.vtk"]

    _run_cli(tmp_path, "hydrate", "runs/cfd_field.vtk")
    assert (tmp_path / "runs" / "cfd_field.vtk").read_bytes() == b"\x07" * (128 * 1024)

    # 7. Lock blocks editing on main until unlocked
    blocked = _run_cli(tmp_path, "add", "cad/rear_wing.stl", check=False)
    assert blocked.returncode != 0
    assert "locked" in blocked.stderr.lower()

    _run_cli(tmp_path, "unlock", "cad/rear_wing.stl", "--force")

    # 8. Merge: structured YAML merges automatically, binary STL raises explicit conflict -> resolve
    wing_main2 = generate_wing_stl(1200.0, 350.0, 10.0, 60, 24, true_flag := True)
    assert true_flag
    (tmp_path / "cad" / "rear_wing.stl").write_bytes(wing_main2)
    (tmp_path / "params" / "vehicle.yaml").write_text(
        "rear_wing:\n  flap_aoa_deg: 12.0\n  slot_gap_mm: 14.0\nvehicle:\n  mass_kg: 205.0\n"
    )
    _run_cli(tmp_path, "add", "cad/rear_wing.stl", "params/vehicle.yaml")
    _run_cli(tmp_path, "commit", "-m", "Mass reduction + 10 deg flap")

    merge_res = _run_cli(tmp_path, "merge", "exp-wing", "--json", check=False)
    merge_data = json.loads(merge_res.stdout)
    assert merge_data["status"] == "conflict"
    assert "params/vehicle.yaml" in merge_data["merged_paths"]
    assert merge_data["conflicts"][0]["path"] == "cad/rear_wing.stl"

    _run_cli(tmp_path, "resolve", "cad/rear_wing.stl", "--theirs")
    _run_cli(tmp_path, "commit", "-m", "Keep exp-wing 18 deg STL")
    assert (tmp_path / "cad" / "rear_wing.stl").read_bytes() == wing_v2

    # 9. Canonicalize standalone STL & verify immediate-sweep GC
    raw_unord = generate_wing_stl(800.0, 250.0, 10.0, 20, 12, False)
    in_stl = tmp_path / "unord.stl"
    out_stl = tmp_path / "canon.stl"
    in_stl.write_bytes(raw_unord)
    _run_cli(tmp_path, "mesh", "canonicalize", str(in_stl), str(out_stl))
    assert out_stl.stat().st_size == len(raw_unord)

    gc_rep = json.loads(_run_cli(tmp_path, "gc", "--json").stdout)
    assert gc_rep["live_snapshots"] >= 3


def test_python_api_derivation_lineage_and_bench(tmp_path: Path) -> None:
    repo = TalosRepository.init(tmp_path, offline=True)
    (tmp_path / "wing.stl").write_bytes(generate_wing_stl(1000.0, 300.0, 14.0, 50, 20, True))
    added = repo.add(["wing.stl"])
    wing_aid = added[0]["artifact_id"]

    (tmp_path / "polar.json").write_text('{"cl": -2.8, "cd": 0.9}')
    polar_aid = repo.add(["polar.json"])[0]["artifact_id"]

    dkey = talos_ci.blake3_hex(b"stage:aero:v1")
    did = repo.record_derivation(
        {
            "type": "derivation",
            "derivation_key": dkey,
            "stage": "aero",
            "profile": "fast",
            "inputs": {"geometry": wing_aid},
            "params": {"velocity_ms": 30.0},
            "solver": {"name": "neuralfoil", "version": "1.0", "digest": "sha256:0000"},
            "outputs": {"polar": polar_aid},
            "metrics": {"cl": -2.8, "cd": 0.9},
            "compute": {
                "wall_seconds": 0.4,
                "cpu_core_hours": 0.001,
                "peak_ram_mb": 128,
                "mesh_cells": 0,
                "atr_units": 0.01,
            },
            "actor": {"type": "human", "id": "tanmay"},
            "created_at": "2026-12-14T00:00:00Z",
        }
    )
    repo.commit("With aero derivation", derivations=[did])

    lin = repo.lineage("polar.json")
    assert len(lin["upstream"]) == 1
    assert lin["upstream"][0]["stage"] == "aero"
    lin_down = repo.lineage("wing.stl")
    assert len(lin_down["downstream"]) == 1
