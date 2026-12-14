"""Seed a running workbench and verify actual HTTP sync through the Talos CLI."""

import os
import subprocess
from pathlib import Path
from tempfile import TemporaryDirectory

import httpx
from talos_ci.mcp_server.hosted import HostedMcpService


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

        talos("login", url, "--username", "smoke-admin", input=f"{password}\n")
        talos("init", str(repo), "--example", "fsae-rear-wing")
        talos("run", "--profile", "fast", "--commit", "Seed workbench smoke", cwd=repo)
        talos("push", remote, "main", cwd=repo)
        clone = Path(root) / "clone"
        talos("clone", remote, str(clone))
        assert (clone / "params" / "wing.yaml").read_bytes() == (repo / "params" / "wing.yaml").read_bytes()
        talos("pull", remote, "main", cwd=clone)

        os.environ["HOME"] = str(home)
        mcp = HostedMcpService(remote)
        assert mcp.list_snapshots()[0]["message"] == "Seed workbench smoke"
        assert mcp.run_pipeline_guarded()["cache_hits"] == 4


if __name__ == "__main__":
    main()
