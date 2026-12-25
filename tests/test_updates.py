"""Update checks and the hand-over to the installer, without any network access."""

import os
import subprocess
import tomllib
from pathlib import Path

import httpx
import pytest
from talos_ci import _optional, updates
from talos_ci.cli import main as cli
from typer.testing import CliRunner

REPO = Path(__file__).parents[1]
OLD = "a" * 64
NEW = "b" * 64


@pytest.fixture
def installed(tmp_path, monkeypatch):
    root = tmp_path / "home" / "app.123"
    root.mkdir(parents=True)
    (root / ".talos-install").write_text(
        f"ref=main\ncommit={OLD}\ncomponents=server cad\nbin_dir=/opt/bin\n"
    )
    monkeypatch.setattr(updates, "_ROOT", root)
    return root


@pytest.fixture
def background_checks(monkeypatch):
    started = []
    monkeypatch.setattr(updates.subprocess, "Popen", lambda args, **_: started.append(args))
    return started


def test_checkout_has_no_update_command_or_checks(tmp_path, monkeypatch, background_checks):
    monkeypatch.setattr(updates, "_ROOT", tmp_path)
    assert updates.find_installation() is None
    assert not updates.update_available()
    assert not background_checks
    result = CliRunner().invoke(cli.app, ["update"])
    assert result.exit_code == 1
    assert "git pull" in result.output


def test_background_check_runs_once_a_day(installed, background_checks):
    latest = installed / ".talos-latest"
    assert not updates.update_available()
    assert not updates.update_available()
    assert len(background_checks) == 1

    latest.write_text(NEW)
    assert updates.update_available()
    assert len(background_checks) == 1

    yesterday = latest.stat().st_mtime - updates.CHECK_INTERVAL - 1
    os.utime(latest, (yesterday, yesterday))
    assert updates.update_available(), "a known update stays visible during the next check"
    assert len(background_checks) == 2

    latest.write_text(OLD)
    assert not updates.update_available()


@pytest.mark.parametrize(
    ("tty", "variable", "shown"),
    [
        (True, None, True),
        (False, None, False),
        (True, "CI", False),
        (True, "TALOS_NO_UPDATE_CHECK", False),
    ],
)
def test_notice_only_interrupts_people(tty, variable, shown, monkeypatch, capsys):
    for name in ("CI", "TALOS_NO_UPDATE_CHECK"):
        monkeypatch.delenv(name, raising=False)
    if variable:
        monkeypatch.setenv(variable, "1")
    monkeypatch.setattr(cli.sys.stderr, "isatty", lambda: tty, raising=False)
    monkeypatch.setattr(updates, "update_available", lambda: True)
    cli._show_update_notice()
    assert ("talos update" in capsys.readouterr().err) is shown


def test_update_stops_when_current_or_only_checking(installed, monkeypatch):
    monkeypatch.setattr(updates, "run_installer", lambda _: pytest.fail("should not install"))
    monkeypatch.setattr(updates, "latest_commit", lambda ref: OLD)
    assert "up to date" in CliRunner().invoke(cli.app, ["update"]).output
    monkeypatch.setattr(updates, "latest_commit", lambda ref: NEW)
    result = CliRunner().invoke(cli.app, ["update", "--check"])
    assert result.exit_code == 0
    assert f"{OLD[:10]} -> {NEW[:10]}" in result.output

    def offline(ref):
        raise httpx.ConnectError("no network")

    monkeypatch.setattr(updates, "latest_commit", offline)
    result = CliRunner().invoke(cli.app, ["update"])
    assert result.exit_code == 1
    assert "no network" in result.output


def test_installer_gets_the_same_choices(installed, monkeypatch):
    script = b'echo "$TALOS_REF|$TALOS_HOME|$TALOS_BIN_DIR|$*"'
    monkeypatch.setattr(
        httpx,
        "get",
        lambda url, **_: httpx.Response(200, content=script, request=httpx.Request("GET", url)),
    )
    ran = []

    def fake_exec(file, args, env):
        ran.append(
            subprocess.run(
                args, check=False, env=env, stdin=0, capture_output=True, text=True
            ).stdout
        )

    monkeypatch.setattr(updates.os, "execvpe", fake_exec)
    stdin = os.dup(0)
    try:
        updates.run_installer(updates.find_installation())
    finally:
        os.dup2(stdin, 0)
        os.close(stdin)
    assert ran == [f"main|{installed.parent}|/opt/bin|server cad\n"]


def test_install_lists_components(installed, monkeypatch):
    monkeypatch.setattr(
        _optional, "find_spec", lambda name: None if name in {"OCP", "h5py"} else name
    )
    output = CliRunner().invoke(cli.app, ["install"]).output
    rows = {row[1]: row for row in map(str.split, output.splitlines()) if len(row) > 2}
    assert set(_optional.COMPONENTS) <= set(rows)
    assert "yes" in rows["server"]
    assert "yes" not in rows["cad"]
    assert "FreeCAD" in rows["cad"]
    assert "yes" not in rows["fluent"]
    assert "yes" not in rows["all"]


@pytest.mark.parametrize(
    ("args", "components"),
    [
        (["lapsim"], ("server", "cad", "lapsim")),
        (["cad"], ("server", "cad")),
        (["cad", "mcp", "mcp"], ("server", "cad", "mcp")),
        (["fluent"], ("server", "cad", "fluent")),
        (["all"], ("all",)),
    ],
)
def test_install_adds_to_the_current_components(args, components, installed, monkeypatch):
    missing = {"talos_lapsim", "mcp", "h5py", "OCP"}
    monkeypatch.setattr(_optional, "find_spec", lambda name: None if name in missing else name)
    ran = []
    monkeypatch.setattr(updates, "run_installer", lambda install: ran.append(install.components))
    assert CliRunner().invoke(cli.app, ["install", *args]).exit_code == 0
    assert ran == [components]


def test_install_stops_when_there_is_nothing_to_do(installed, tmp_path, monkeypatch):
    monkeypatch.setattr(updates, "run_installer", lambda _: pytest.fail("should not install"))
    monkeypatch.setattr(_optional, "find_spec", lambda name: name)
    result = CliRunner().invoke(cli.app, ["install", "cad"])
    assert result.exit_code == 0
    assert "Already installed: cad" in result.output

    result = CliRunner().invoke(cli.app, ["install", "cadd"])
    assert result.exit_code == 1
    assert "Unknown component: cadd" in result.output

    monkeypatch.setattr(updates, "_ROOT", tmp_path)
    monkeypatch.setattr(_optional, "find_spec", lambda name: None)
    result = CliRunner().invoke(cli.app, ["install", "cad", "mcp"])
    assert result.exit_code == 1
    assert "uv sync --no-dev --extra cad --extra mcp" in result.output


def test_component_list_matches_the_package():
    project = tomllib.loads((REPO / "pyproject.toml").read_text())["project"]
    assert set(_optional.COMPONENTS) == set(project["optional-dependencies"])


def test_missing_component_hint_uses_the_install_command(installed):
    hint = _optional.install_hint("lapsim")
    assert "  talos install lapsim\n" in hint
    assert "uv sync" not in hint


def test_installer_writes_what_the_cli_reads():
    script = (REPO / "site" / "install.sh").read_text()
    assert r"'ref=%s\ncommit=%s\ncomponents=%s\nbin_dir=%s\n'" in script
    assert ">.talos-install" in script
