"""Seed a running workbench and verify actual HTTP sync through the Talos CLI."""

import os
import subprocess
from pathlib import Path
from tempfile import TemporaryDirectory

import httpx
import pyarrow as pa
import pyarrow.parquet as pq
import yaml
from talos_ci._optional import missing_modules
from talos_ci.mcp_server.hosted import HostedMcpService

STARTER = "fsae-rear-wing"
COMMIT = "Seed workbench smoke"


def seed_plain(repo: Path) -> None:
    files = {
        "talos.yaml": {
            "version": 1,
            "project": {"name": "workbench-smoke"},
            "stages": {},
        },
        "params/wing.yaml": {
            "main": {"chord_mm": 300.0, "aoa_deg": 6.0},
            "flap": {"chord_mm": 140.0, "aoa_deg": 14.0},
        },
    }
    for name, data in files.items():
        path = repo / name
        path.parent.mkdir(exist_ok=True)
        path.write_text(yaml.safe_dump(data, sort_keys=False))
    (repo / "build").mkdir(exist_ok=True)
    distance = [2.5 * step for step in range(240)]
    speed = [30.0 + step % 40 for step in range(240)]
    pq.write_table(
        pa.table({"distance_m": distance, "speed_ms": speed}), repo / "build" / "lap_traces.parquet"
    )


def main() -> None:
    url = os.environ.get("TALOS_E2E_URL", "http://127.0.0.1:8080")
    password = os.environ.get("TALOS_E2E_PASSWORD", "workbench smoke pass")
    remote = f"{url}/workbench-demo"
    with TemporaryDirectory(prefix="talos-smoke-") as root:
        home = Path(root) / "home"
        home.mkdir()
        repo = Path(root) / "wing"

        def talos(*args: str, cwd: Path | None = None, input: str | None = None):
            subprocess.run(
                ["talos", *args], cwd=cwd, input=input, text=True, check=True,
                env={**os.environ, "HOME": str(home)},
            )

        with httpx.Client(base_url=url, headers={"X-Talos-Request": "1"}, timeout=15) as session:
            session.post("/api/session", json={"username": "smoke-admin", "password": password}).raise_for_status()
            session.post("/api/projects", json={"name": "workbench-demo"}).raise_for_status()
            plugins = session.get("/api/plugins")
            plugins.raise_for_status()
            starter = STARTER in plugins.json()["templates"] and not missing_modules("lapsim")

        talos("login", url, "--username", "smoke-admin", input=f"{password}\n")
        if starter:
            talos("init", str(repo), "--example", STARTER)
            talos("run", "--profile", "fast", "--commit", COMMIT, cwd=repo)
        else:
            talos("init", str(repo))
            seed_plain(repo)
            talos("add", "talos.yaml", "params/wing.yaml", "build/lap_traces.parquet", cwd=repo)
            talos("commit", "-m", COMMIT, cwd=repo)
        talos("push", remote, "main", cwd=repo)
        clone = Path(root) / "clone"
        talos("clone", remote, str(clone))
        for name in ("params/wing.yaml", "build/lap_traces.parquet"):
            assert (clone / name).read_bytes() == (repo / name).read_bytes()
        talos("pull", remote, "main", cwd=clone)

        os.environ["HOME"] = str(home)
        mcp = HostedMcpService(remote)
        assert mcp.list_snapshots()[0]["message"] == COMMIT
        report = mcp.run_pipeline_guarded()
        assert report["passed"], report["gates"]
        assert report["cache_hits"] == (4 if starter else 0)


if __name__ == "__main__":
    main()
