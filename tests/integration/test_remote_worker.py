"""Tests for P4: remote worker pool, lease-based dispatch, live event streaming, cancellation, and Slurm executor."""

from __future__ import annotations

import os
import stat
import threading
import time
from pathlib import Path

import pytest
from fastapi.testclient import TestClient
from talos_ci.server import ServerSettings, create_app
from talos_ci.worker_agent import TalosWorkerAgent
from talos_ci.workers import RunCancelledError
from talos_ci.workers.slurm_runner import build_sbatch_script, run_slurm_step

WRITE = {"X-Talos-Request": "1"}


def _install_fake_slurm(tmp_path: Path, *, mode: str = "ok") -> Path:
    bin_dir = tmp_path / "slurmbin"
    bin_dir.mkdir(parents=True, exist_ok=True)
    state_file = tmp_path / "slurm_state"
    cancel_log = tmp_path / "scancel.log"

    (bin_dir / "sbatch").write_text(
        f"""#!/usr/bin/env bash
set -e
script="$2"
out_file=$(grep '^#SBATCH --output=' "$script" | cut -d= -f2-)
echo "Time = 1" > "$out_file"
echo "GAMG: Solving for p, Initial residual = 0.05, Final residual = 0.001, No Iterations 3" >> "$out_file"
echo "slurm_step_ok" >> "$out_file"
if [ "{mode}" = "sleep" ]; then
  echo "RUNNING" > "{state_file}"
else
  echo "COMPLETED" > "{state_file}"
fi
echo "99123"
""",
        encoding="utf-8",
    )
    (bin_dir / "squeue").write_text(
        f"""#!/usr/bin/env bash
if [ -f "{state_file}" ] && [ "$(cat "{state_file}")" = "RUNNING" ]; then
  echo "RUNNING"
fi
""",
        encoding="utf-8",
    )
    (bin_dir / "sacct").write_text(
        """#!/usr/bin/env bash
echo "COMPLETED|0:0"
""",
        encoding="utf-8",
    )
    (bin_dir / "scancel").write_text(
        f"""#!/usr/bin/env bash
echo "$@" >> "{cancel_log}"
echo "CANCELLED" > "{state_file}"
""",
        encoding="utf-8",
    )
    for name in ("sbatch", "squeue", "sacct", "scancel"):
        p = bin_dir / name
        p.chmod(p.stat().st_mode | stat.S_IEXEC)
    return bin_dir


def test_remote_worker_pool_dispatch_execute_stream_and_cancel(tmp_path: Path) -> None:
    settings = ServerSettings(
        data_dir=tmp_path / "data",
        worker_execution_mode="remote",
        worker_secret="shared-lab-secret",
    )
    app = create_app(settings)
    with TestClient(app, base_url="https://talos.test") as client:
        assert client.post(
            "/api/projects",
            json={"name": "remote-aero", "template": "fsae-rear-wing"},
            headers=WRITE,
        ).status_code == 201

        # Connect a remote worker agent backed by TestClient
        agent = TalosWorkerAgent(
            server_url="https://talos.test",
            name="lab-workstation-01",
            worker_secret="shared-lab-secret",
            cache_dir=tmp_path / "worker-cache",
            executor="docker",
            cpus=16,
            memory_gb=64,
            client=client,
        )
        reg = agent.register()
        assert reg["worker"]["online"] is True

        sess = client.get("/api/session").json()
        assert sess["capabilities"]["workers"]["online"] == 1
        assert sess["capabilities"]["workers"]["docker_online"] == 1

        # Enqueue a run -> queued for remote worker instead of executing inline
        run_resp = client.post(
            "/api/repos/remote-aero/runs",
            json={"profile": "fast", "rev": "main"},
            headers=WRITE,
        )
        assert run_resp.status_code == 202, run_resp.text
        run_id = run_resp.json()["id"]
        assert client.get(f"/api/repos/remote-aero/runs/{run_id}").json()["state"] == "queued"

        # Worker polls, claims lease, executes pipeline against local checkout, and completes
        job = agent.poll_once()
        assert job is not None
        assert job["run_id"] == run_id
        assert job["repo"] == "remote-aero"

        repo_root = app.state.projects.open("remote-aero").root
        done = agent.execute_job(job, local_repo_root=repo_root)
        assert done["state"] == "completed"

        final = client.get(f"/api/repos/remote-aero/runs/{run_id}").json()
        assert final["state"] == "completed"
        assert final["passed"] is True
        assert final["report"]["profile"] == "fast"

        # Second run -> test cancellation signal via heartbeat
        run2 = client.post(
            "/api/repos/remote-aero/runs",
            json={"profile": "fast", "rev": "main"},
            headers=WRITE,
        ).json()
        job2 = agent.poll_once()
        assert job2 is not None and job2["run_id"] == run2["id"]
        assert client.post(f"/api/repos/remote-aero/runs/{run2['id']}/cancel", json={}, headers=WRITE).status_code == 200
        hb = client.post(
            f"/api/workers/{agent.worker_id}/heartbeat",
            json={"run_id": run2["id"], "lease_token": job2["lease_token"]},
            headers={**WRITE, "X-Talos-Worker-Secret": "shared-lab-secret"},
        )
        assert hb.status_code == 200
        assert hb.json()["cancel_requested"] is True


def test_slurm_executor_script_generation_streaming_and_cancel(tmp_path: Path, monkeypatch) -> None:
    case_dir = tmp_path / "case"
    case_dir.mkdir()
    script = build_sbatch_script(
        case_dir=case_dir,
        command="mpirun -np 8 simpleFoam -parallel",
        image="opencfd/openfoam-default:2406",
        job_name="talos-test-solve",
        log_file=case_dir / "slurm.out",
        cpus=8,
        memory_gb=32,
        partition="aero-gpu",
        account="fsae2026",
        container_runtime="apptainer",
        mpi=True,
    )
    assert "#SBATCH --partition=aero-gpu" in script
    assert "#SBATCH --account=fsae2026" in script
    assert "apptainer exec" in script
    assert "OMPI_MCA_btl_vader_single_copy_mechanism=none" in script

    bin_ok = _install_fake_slurm(tmp_path / "ok", mode="ok")
    monkeypatch.setenv("PATH", f"{bin_ok}:{os.environ.get('PATH', '')}")
    logs: list[str] = []
    out = run_slurm_step(
        case_dir=case_dir,
        command="simpleFoam",
        image="opencfd/openfoam-default:2406",
        run_id="slurm01",
        stage="aero",
        step="solve",
        on_log_line=logs.append,
        slurm_config={"partition": "cfd", "poll_interval_s": 0.05},
    )
    assert "slurm_step_ok" in out
    assert any("Submitted Slurm job 99123" in ln for ln in logs)

    # Cancel triggers scancel
    bin_sleep = _install_fake_slurm(tmp_path / "sleep", mode="sleep")
    monkeypatch.setenv("PATH", f"{bin_sleep}:{os.environ.get('PATH', '')}")
    cancel = threading.Event()

    def _trigger():
        time.sleep(0.15)
        cancel.set()

    t = threading.Thread(target=_trigger, daemon=True)
    t.start()
    with pytest.raises(RunCancelledError):
        run_slurm_step(
            case_dir=case_dir,
            command="simpleFoam",
            image="opencfd/openfoam-default:2406",
            cancel=cancel,
            slurm_config={"poll_interval_s": 0.05},
        )
    t.join(timeout=2)
    assert "99123" in (tmp_path / "sleep" / "scancel.log").read_text()
