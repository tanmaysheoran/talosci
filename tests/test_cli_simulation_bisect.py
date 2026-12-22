import os

import pytest
import yaml
from talos_ci import TalosRepository
from talos_ci._optional import MissingExtraError, require_extra
from test_cli_worktree_history import data


def test_bisect_runs_real_pipeline_profile_without_touching_source(fixture_plugin, tmp_path):
    try:
        require_extra("ci")
    except MissingExtraError as error:
        pytest.skip(str(error))
    repo = TalosRepository.init(tmp_path / "project", offline=True)
    root = repo.root
    input_file = "panel.yaml"
    if os.name == "posix":
        input_file = "current.yaml"
        (root / input_file).symlink_to("panel.yaml")
    (root / "talos.yaml").write_text(
        """profiles:
  fast: {}
stages:
  mesh:
    worker: fixture.mesh
    inputs: {spec: INPUT_PANEL}
    outputs: {mesh: outputs/panel.stl}
gates:
  - name: resolution
    stage: mesh
    assert: metrics.triangle_count >= 500
""".replace("INPUT_PANEL", input_file)
    )
    snapshots = []
    for span in [24, 20, 8, 6]:
        panel = {"span_mm": 600.0, "tilt_deg": 10.0, "segments": span}
        (root / "panel.yaml").write_text(yaml.safe_dump({"panel": panel}))
        repo.add(sorted({"panel.yaml", "talos.yaml", input_file}))
        snapshots.append(repo.commit(f"span {span}"))
    seed = data(root, "bisect", "start", snapshots[0], snapshots[-1], "--max-runs", "2")
    assert seed["runs"] == 0
    result = data(root, "bisect", "run", "--profile", "fast", "--max-atr", "1")
    assert result["first_bad"] == snapshots[2]
    assert result["runs"] == 2
    assert not (root / "outputs").exists()
    assert repo.resolve_rev("HEAD") == snapshots[-1]
