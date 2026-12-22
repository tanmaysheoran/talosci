"""Verify the hardened container runner shared by worker plugins."""

from __future__ import annotations

import os
import stat
import threading
import time
from pathlib import Path

import pytest
from talos_ci.server import ServerSettings
from talos_ci.workers import RunCancelledError
from talos_ci.workers.docker_runner import probe_docker, run_container


def _install_fake_docker(tmp_path: Path, body: str) -> Path:
    bin_dir = tmp_path / "fakebin"
    bin_dir.mkdir(exist_ok=True)
    docker_script = bin_dir / "docker"
    docker_script.write_text("#!/usr/bin/env bash\n" + body, encoding="utf-8")
    docker_script.chmod(docker_script.stat().st_mode | stat.S_IEXEC)
    return bin_dir


def test_fake_docker_runner_flags_allowlist_sentinel_and_kill(tmp_path: Path, monkeypatch) -> None:
    args_log = tmp_path / "docker_args.log"
    kills_log = tmp_path / "docker_kills.log"
    bin_dir = _install_fake_docker(
        tmp_path,
        f"""
if [ "$1" = "kill" ]; then
  echo "$@" >> "{kills_log}"
  exit 0
fi
printf '%s\\n' "$@" > "{args_log}"
if [ "${{FAKE_MISSING_SENTINEL:-0}}" = "1" ]; then
  echo "TALOS_MOUNT_MISSING" >&2
  exit 86
fi
if [ "${{FAKE_SLEEP:-0}}" = "1" ]; then
  echo "running..."
  sleep 10
  exit 0
fi
echo "fake ok"
exit 0
""",
    )
    monkeypatch.setenv("PATH", f"{bin_dir}:{os.environ.get('PATH', '')}")

    case_dir = tmp_path / "case"
    case_dir.mkdir()

    with pytest.raises(ValueError, match="allowlist"):
        run_container(
            case_dir=case_dir,
            command="echo hi",
            image="evil/image:latest",
            allowed_images=["opencfd/openfoam-default:2406"],
        )

    out = run_container(
        case_dir=case_dir,
        command="echo hi",
        image="opencfd/openfoam-default:2406",
        run_id="run123456789",
        stage="aero",
        step="mesh",
        cpus=16,
        memory_gb=64,
        max_cpus=4,
        max_memory_gb=8,
        allowed_images=["opencfd/openfoam-default:2406"],
    )
    assert "fake ok" in out
    recorded = args_log.read_text().splitlines()
    for flag in ("--rm", "--init", "--network", "none", "--cap-drop", "ALL", "--security-opt", "no-new-privileges", "--pids-limit", "--user"):
        assert flag in recorded, recorded
    assert "--cpus=4" in recorded
    assert "--memory=8g" in recorded
    assert "talos-run123456789-aero-mesh" in recorded

    monkeypatch.setenv("FAKE_MISSING_SENTINEL", "1")
    with pytest.raises(RuntimeError, match="Docker can't see"):
        run_container(
            case_dir=case_dir,
            command="echo hi",
            image="opencfd/openfoam-default:2406",
            allowed_images=["opencfd/openfoam-default:2406"],
        )
    monkeypatch.delenv("FAKE_MISSING_SENTINEL")

    monkeypatch.setenv("FAKE_SLEEP", "1")
    cancel = threading.Event()

    def trigger_cancel():
        time.sleep(0.3)
        cancel.set()

    t = threading.Thread(target=trigger_cancel, daemon=True)
    t.start()
    with pytest.raises(RunCancelledError):
        run_container(
            case_dir=case_dir,
            command="sleep 10",
            image="opencfd/openfoam-default:2406",
            run_id="cancelrun001",
            stage="aero",
            step="solve",
            cancel=cancel,
        )
    t.join(timeout=2)
    assert kills_log.is_file()
    assert "talos-cancelrun001-aero-solve" in kills_log.read_text()


def test_docker_probe_requires_opt_in(tmp_path: Path, monkeypatch) -> None:
    monkeypatch.setenv("PATH", str(_install_fake_docker(tmp_path, "echo 27.0\n")) + ":/usr/bin:/bin")
    disabled = probe_docker(ServerSettings(docker_images=("lab/solver:1",)))
    assert (disabled["enabled"], disabled["available"]) == (False, False)
    enabled = probe_docker(
        ServerSettings(docker_images=("lab/solver:1",), allow_docker_workers=True)
    )
    assert (enabled["available"], enabled["server_version"]) == (True, "27.0")
    assert enabled["default_image"] == "lab/solver:1"
