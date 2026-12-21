from __future__ import annotations

import json
import math
import os
import signal
import subprocess
import sys
import tempfile

import typer

from .application import _emit_json, _open_repo, _require_cli_extra, app

bisect = typer.Typer(
    help="Find a regression with a bounded, resumable first-parent search.", no_args_is_help=True
)
app.add_typer(bisect, name="bisect")


@bisect.command("start")
def start(good: str, bad: str, max_runs: int = typer.Option(12, "--max-runs", min=1)) -> None:
    """Record known passing and failing endpoints and a total run budget."""
    _emit_json(_open_repo().bisect_start(good, bad, max_runs))


@bisect.command("status")
def status() -> None:
    """Show the interval, previous results and remaining run budget."""
    _emit_json(_open_repo().bisect_status())


@bisect.command("reset")
def reset() -> None:
    """Clear the search and its retention pin."""
    _open_repo().bisect_reset()


def run_probe(runner: dict, directory: str, snapshot: str) -> bool:
    profile = runner["profile"]
    if profile:
        argv = [sys.executable, "-m", "talos_ci.cli.main", "run", "--profile", profile, "--json"]
        if runner["max_atr"] is not None:
            argv.extend(["--max-atr", str(runner["max_atr"])])
    else:
        argv = runner["argv"]
    env = dict(os.environ, TALOS_BISECT_SNAPSHOT=snapshot, TALOS_NO_UPDATE_CHECK="1")
    with subprocess.Popen(
        argv,
        cwd=directory,
        env=env,
        stdout=subprocess.PIPE if profile else subprocess.DEVNULL,
        text=True,
        start_new_session=os.name == "posix",
    ) as process:
        try:
            stdout, _ = process.communicate(timeout=runner["timeout"])
        except (KeyboardInterrupt, subprocess.TimeoutExpired) as exc:
            if os.name == "posix":
                try:
                    os.killpg(process.pid, signal.SIGKILL)
                except ProcessLookupError:
                    pass
            else:
                process.kill()
            process.communicate()
            if isinstance(exc, KeyboardInterrupt):
                raise
            raise RuntimeError(f"bisect probe timed out at {snapshot}") from exc
    if profile:
        try:
            outcome = json.loads(stdout)
            passed = outcome["passed"]
            if any(gate["status"] == "skipped" for gate in outcome["gates"]):
                raise RuntimeError(
                    f"simulation skipped gates at {snapshot}; all gates must be evaluated"
                )
        except (ValueError, KeyError, TypeError) as exc:
            raise RuntimeError(f"simulation returned no outcome at {snapshot}") from exc
        if isinstance(passed, bool) and process.returncode == int(not passed):
            return passed
    elif process.returncode in (0, 1):
        return process.returncode == 0
    raise RuntimeError(
        f"bisect probe returned unexpected status {process.returncode} at {snapshot}"
    )


@bisect.command("run")
def run(
    argv: list[str] | None = typer.Argument(
        None, help="Probe command after --. Use exit 0 for good or 1 for bad."
    ),
    profile: str | None = typer.Option(
        None, "--profile", help="Run this Talos simulation profile and use its gate result."
    ),
    max_atr: float | None = typer.Option(
        None, "--max-atr", min=0, help="ATR budget per simulation probe."
    ),
    timeout: float | None = typer.Option(
        None, "--timeout", min=0.01, help="Seconds per probe (default 300)."
    ),
    steps: int | None = typer.Option(
        None, "--steps", min=1, help="Maximum probes in this invocation."
    ),
) -> None:
    """Run the persisted probe or simulation in private snapshot checkouts."""
    if any(value is not None and not math.isfinite(value) for value in (max_atr, timeout)):
        raise typer.BadParameter("The ATR budget and timeout must be finite.")
    repo = _open_repo()
    lease = repo.bisect_lock()
    try:
        report = repo.bisect_status()
        if report["status"] != "active":
            _emit_json(report)
            if report["status"] == "exhausted":
                raise typer.Exit(2)
            return
        runner = report["runner"]
        if (profile and argv) or (max_atr is not None and not profile):
            raise typer.BadParameter(
                "Choose either a command or --profile; --max-atr requires --profile."
            )
        if argv or profile:
            runner = {
                "argv": argv or [],
                "profile": profile,
                "max_atr": max_atr,
                "timeout": timeout or 300.0,
            }
        elif timeout is not None or not runner:
            raise typer.BadParameter(
                "Specify a probe command or --profile on the first invocation."
            )
        if runner["profile"]:
            _require_cli_extra("ci")
        attempts = min(report["max_runs"] - report["runs"], steps or report["max_runs"])
        for _ in range(attempts):
            probe = repo.bisect_next(runner)
            if probe["status"] != "probe":
                report = probe
                break
            snapshot = probe["candidate"]
            with tempfile.TemporaryDirectory(prefix="talos-bisect-") as directory:
                repo.bisect_materialize(snapshot, directory)
                passed = run_probe(runner, directory, snapshot)
            report = repo.bisect_result(snapshot, passed)
            if report["status"] != "active":
                break
        _emit_json(report)
        if report["status"] == "exhausted":
            raise typer.Exit(2)
    finally:
        del lease
