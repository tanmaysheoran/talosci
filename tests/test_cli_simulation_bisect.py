import os

import pytest
from talos_ci import TalosRepository, generate_wing_stl
from talos_ci._optional import MissingExtraError, require_extra
from test_cli_worktree_history import data


def test_bisect_runs_real_pipeline_profile_without_touching_source(tmp_path):
    try:
        require_extra("ci")
    except MissingExtraError as error:
        pytest.skip(str(error))
    repo = TalosRepository.init(tmp_path / "project", offline=True)
    root = repo.root
    input_file = "wing.stl"
    if os.name == "posix":
        input_file = "current.stl"
        (root / input_file).symlink_to("wing.stl")
    (root / "talos.yaml").write_text(
        """profiles:
  fast: {}
stages:
  mesh:
    worker: talos.workers.geometry
    inputs: {cad: INPUT_WING}
    outputs: {mesh: outputs/wing.stl}
gates:
  - name: resolution
    stage: mesh
    assert: metrics.triangle_count >= 800
""".replace("INPUT_WING", input_file)
    )
    snapshots = []
    for span in [24, 20, 8, 6]:
        (root / "wing.stl").write_bytes(generate_wing_stl(span_segs=span, chord_segs=12))
        repo.add(sorted({"wing.stl", "talos.yaml", input_file}))
        snapshots.append(repo.commit(f"span {span}"))
    seed = data(root, "bisect", "start", snapshots[0], snapshots[-1], "--max-runs", "2")
    assert seed["runs"] == 0
    result = data(root, "bisect", "run", "--profile", "fast", "--max-atr", "1")
    assert result["first_bad"] == snapshots[2]
    assert result["runs"] == 2
    assert not (root / "outputs").exists()
    assert repo.resolve_rev("HEAD") == snapshots[-1]
