"""Generic TalosCI plugin used to test the host without a domain package."""

from pathlib import Path

from talos_ci.workers import WorkerSpec

ROOT = Path(__file__).resolve().parent
MESH = WorkerSpec("talos_fixture.workers:run_mesh", "fixture-mesh:v1", extra="ci")
LOAD = WorkerSpec("talos_fixture.workers:run_load", "fixture-load:v1", extra="ci")
SCORE = WorkerSpec("talos_fixture.workers:run_score", "fixture-score:v1", extra="ci")
CONTAINER = WorkerSpec(
    "talos_fixture.workers:run_load", "fixture-container:v1", hosted=False, extra="ci"
)

PLUGIN = {
    "router": "talos_fixture.routes:router",
    "templates": {"fixture-panel": ROOT / "examples" / "fixture-panel"},
    "web": ROOT / "web",
    "enrich_diff": "talos_fixture.hooks:enrich_diff",
    "reports": {"fixture_brief": "talos_fixture.hooks:brief"},
    "stage_params": "talos_fixture.hooks:stage_params",
}

ENTRY_POINTS = {
    "talos_ci.plugins.v1": {"fixture": "talos_fixture:PLUGIN"},
    "talos_ci.workers": {
        "fixture.mesh": "talos_fixture:MESH",
        "fixture.load": "talos_fixture:LOAD",
        "fixture.score": "talos_fixture:SCORE",
        "fixture.container": "talos_fixture:CONTAINER",
    },
}
