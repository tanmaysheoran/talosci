import json
import os
import subprocess
import sys

import pytest
import typer
from talos_ci.cli import main as entry
from talos_ci.cli.dispatch import MODULES

INVENTORY = [
    *("version", "help", "gpu", "lineage", "gc", "unstage", "restore", "reset", "rm"),
    *("mv", "show", "stash", "commit", "log", "diff", "merge", "resolve"),
    *("config", "whoami", "logout", "login", "install", "update", "fsck"),
    *("archive", "branch", "switch", "reflog", "tag", "push", "pull"),
    *("clone", "fetch", "rebase", "revert", "cherry-pick", "ui", "serve"),
    *("export-demo", "run", "circuits", "report", "init", "status", "add"),
    *("checkout", "hydrate", "lock", "unlock", "inspect", "blame", "parameter-history"),
    *("grep", "mesh", "mcp", "audit", "remote", "server", "worker", "git"),
    *("bundle", "patch", "extension", "signature", "submodule", "bisect"),
    *("worktree", "sparse-checkout"),
]
NESTED = {
    "mesh": "inspect canonicalize verify preview bench",
    "mcp": "serve",
    "audit": "verify summary",
    "remote": "refs ssh-serve add list remove",
    "server": "user",
    "worker": "start",
    "git": "import export",
    "bundle": "create verify restore",
    "patch": "export apply",
    "extension": "approve revoke",
    "signature": "trust untrust sign verify",
    "submodule": "pin list restore",
    "bisect": "start status reset run",
    "worktree": "list add remove",
    "sparse-checkout": "list set disable",
}


@pytest.fixture
def python(tmp_path):
    env = {
        **os.environ,
        "TALOS_CONFIG_DIR": str(tmp_path / "config"),
        "COLUMNS": "100",
        "TERM": "dumb",
        "NO_COLOR": "1",
    }

    def run(*args, **extra):
        return subprocess.run(
            [sys.executable, "-B", *args],
            cwd=tmp_path,
            env={**env, **extra},
            capture_output=True,
            text=True,
            check=False,
        )

    return run


@pytest.fixture
def script(python):
    def run(source, *args, **extra):
        result = python("-c", source, *args, **extra)
        assert result.returncode == 0, result.stdout + result.stderr
        return result.stdout

    return run


def walk(command, path=()):
    yield path, command
    for name, child in getattr(command, "commands", {}).items():
        yield from walk(child, (*path, name))


def test_inventory_and_order():
    root = typer.main.get_command(entry.app)
    plain = typer.core.TyperGroup(commands=dict.fromkeys(INVENTORY))
    assert root.list_commands(None) == plain.list_commands(None)
    assert list(root.commands) == INVENTORY
    for name, children in NESTED.items():
        assert list(root.commands[name].commands) == children.split()
    assert list(root.commands["server"].commands["user"].commands) == ["add"]
    assert root.commands["remote"].commands["ssh-serve"].hidden
    assert sum(1 for _ in walk(root)) == 111


def test_deferred_help_matches_eager_registration(script):
    output = script("""
import typer
from typer.testing import CliRunner
from talos_ci.cli.application import app
from talos_ci.cli.dispatch import _registered_view, register

runner = CliRunner()
names = typer.main.get_command(app).list_commands(None)
deferred = {n: runner.invoke(app, [n, "--help"], prog_name="talos").output for n in reversed(names)}
deferred[""] = runner.invoke(app, ["--help"], prog_name="talos").output
register()
plain = _registered_view(app)
root = typer.main.get_command(plain)
assert type(root.commands) is dict
assert root.list_commands(None) == names
assert list(root.commands) == list(typer.main.get_command(app).commands)
def walk(command, path):
    a = runner.invoke(app, [*path, "--help"], prog_name="talos")
    b = runner.invoke(plain, [*path, "--help"], prog_name="talos")
    assert a.exit_code == b.exit_code == 0, (path, a.output, b.output)
    assert a.output == b.output, path
    assert runner.invoke(app, ["help", *path], prog_name="talos").output == a.output, path
    if len(path) < 2:
        assert deferred[" ".join(path)] == b.output, path
    return 1 + sum(walk(c, [*path, n]) for n, c in getattr(command, "commands", {}).items())
print(walk(root, []))
""")
    assert output.strip() == "111"


@pytest.mark.parametrize(
    ("args", "modules"),
    [
        (["version"], []),
        (["status", "--json"], ["workspace"]),
        (["remote", "list"], ["interchange", "remotes"]),
        (["branch", "--json"], ["references"]),
    ],
)
def test_commands_load_only_their_modules(args, modules, python, script):
    assert python("-m", "talos_ci.cli.main", "init", ".").returncode == 0
    output = script(
        """
import json
import sys
from talos_ci.cli.dispatch import MODULES
from talos_ci.cli.main import app
sys.argv = ["talos", *sys.argv[1:]]
try:
    app()
except SystemExit as exc:
    assert not exc.code
print()
print(json.dumps([[m for m in MODULES if f"talos_ci.cli.{m}" in sys.modules],
                  [m for m in ("pydantic", "rich.table") if m in sys.modules]]))
""",
        *args,
    )
    loaded, libraries = json.loads(output.splitlines()[-1])
    assert loaded == modules
    assert "pydantic" not in libraries
    if args == ["version"] and typer.__version__ == "0.29.3":
        assert not libraries


def test_missing_scalar_values_match_typer_processing():
    root = typer.main.get_command(entry.app)
    status = root.get_command(None, "status")
    for command, names in [
        (root, {"install_completion", "show_completion", "help"}),
        (status, {"as_json", "help"}),
    ]:
        ctx = command.context_class(command)
        params = command.get_params(ctx)
        optimized = {param.name for param in params if "process_value" in vars(param)}
        assert optimized == (names if typer.__version__ == "0.29.3" else set())
        for param in params:
            if param.name in optimized:
                assert param.process_value(ctx, None) is type(param).process_value(param, ctx, None)


def test_required_and_invalid_values_use_normal_dispatch(python):
    result = python("-m", "talos_ci.cli.main", "worker", "start")
    assert result.returncode == 2
    assert "--server" in result.stderr
    result = python("-m", "talos_ci.cli.main", "log", "--limit", "many")
    assert result.returncode == 2
    assert "--limit" in result.stderr


def test_usage_errors_do_not_load_commands(script):
    script("""
import sys
import typer
from typer.testing import CliRunner
from talos_ci.cli.dispatch import MODULES
from talos_ci.cli.main import app
result = CliRunner().invoke(app, ["statsu"])
assert result.exit_code == 2
assert "No such command 'statsu'" in result.output
if typer.__version__ == "0.29.3":
    assert "status" in result.stderr
    assert not result.stdout
assert not [m for m in MODULES if f"talos_ci.cli.{m}" in sys.modules]
""")


def test_completion_loads_matching_commands(script):
    output = script(
        "import sys; sys.argv = ['talos']; from talos_ci.cli.main import app; app()",
        _TALOS_COMPLETE="complete_bash",
        COMP_WORDS="talos sta",
        COMP_CWORD="1",
    )
    assert set(output.split()) == {"stash", "status"}


def test_separators_leases_and_repository_errors(python):
    def talos(*args):
        return python("-m", "talos_ci.cli.main", *args)

    outside = talos("status")
    assert outside.returncode == 1
    assert outside.stderr.startswith("error: ")
    assert "Traceback" not in outside.stderr
    assert not outside.stdout
    assert talos("init", ".").returncode == 0
    assert talos("log", "--json", "--", "part.stl").returncode == 0
    lease = talos("push", "--force-with-lease=main:" + "a" * 64)
    assert lease.returncode == 1, lease.stderr
    assert "No such option" not in lease.stderr
    assert "VALID" in talos("audit", "summary").stdout
    assert "AUDIT CHAIN VERIFIED" in talos("audit", "verify").stdout


def test_later_registrations_keep_their_place(script):
    script("""
import typer
from typer.testing import CliRunner
from talos_ci.cli.main import app

@app.command("extra")
def extra(count: int = typer.Option(2)):
    typer.echo(f"count {count}")

group = typer.Typer()
app.add_typer(group, name="extras")

@group.command("one")
def one():
    typer.echo("one")

@group.command("two")
def two():
    typer.echo("two")

@app.command("version")
def version():
    typer.echo("replaced")

runner = CliRunner()
assert runner.invoke(app, ["extra", "--count", "4"]).output == "count 4\\n"
assert runner.invoke(app, ["extras", "two"]).output == "two\\n"
assert runner.invoke(app, ["version"]).output == "replaced\\n"
names = list(typer.main.get_command(app).commands)
assert names.index("extra") == names.index("grep") + 1 == names.index("mesh") - 1
assert names[-1] == "extras"
""")


def test_listing_and_rebuilding_keeps_modules_deferred(script):
    script("""
import sys
import typer
from talos_ci.cli.dispatch import MODULES
from talos_ci.cli.main import app

for _ in range(3):
    root = typer.main.get_command(app)
    plain = typer.core.TyperGroup(commands=dict.fromkeys(root.commands))
    assert root.list_commands(None) == plain.list_commands(None)
    assert not [m for m in MODULES if f"talos_ci.cli.{m}" in sys.modules]
    assert root.get_command(None, "version").name == "version"
""")


def test_deferred_builds_preserve_custom_dispatch_and_registration(script):
    script("""
import typer
from typer.testing import CliRunner
from talos_ci.cli.application import TalosGroup, app

calls = []

class CustomCommand(typer.core.TyperCommand):
    def get_params(self, ctx):
        calls.append("get_params")
        params = super().get_params(ctx)
        assert all("process_value" not in vars(param) for param in params)
        return params

def validated(value):
    calls.append(value)
    if value is True:
        raise typer.BadParameter("custom validation")
    return value

@app.command("status", cls=CustomCommand)
def replacement(flag: bool | None = typer.Option(None, "--flag/--no-flag", callback=validated)):
    typer.echo(f"replacement {flag}")

first = typer.main.get_command(app)
assert first.get_command(None, "remote").name == "remote"
assert first.get_command(None, "status").name == "status"
commands = tuple(app.registered_commands)
groups = tuple(app.registered_groups)
runner = CliRunner()
for args, expected in [([], None), (["--no-flag"], False), (["--flag"], True)]:
    calls.clear()
    result = runner.invoke(app, ["status", *args])
    assert calls.count("get_params") >= 1
    assert any(value is expected for value in calls)
    if expected is True:
        assert result.exit_code == 2, result.output
        assert "custom validation" in result.output
    else:
        assert result.exit_code == 0, result.output
        assert result.output == f"replacement {expected}\\n"
assert tuple(app.registered_commands) == commands
assert tuple(app.registered_groups) == groups

other = typer.Typer(cls=TalosGroup)
other.callback()(lambda: None)
other.command("custom")(lambda: None)
assert list(typer.main.get_command(other).commands) == ["custom"]
""")


def test_command_table_supports_group_mutation():
    root = typer.main.get_command(entry.app)
    command = root.get_command(None, "status")
    assert root.commands.get("absent") is None
    assert "absent" not in root.commands
    root.commands["another"] = command
    assert root.get_command(None, "another") is command
    plain = typer.core.TyperGroup(commands=dict.fromkeys([*INVENTORY, "another"]))
    assert root.list_commands(None) == plain.list_commands(None)
    del root.commands["another"]
    assert dict(root.commands).keys() == set(INVENTORY)


def test_entry_module_exposes_command_modules():
    for name in MODULES:
        assert getattr(entry, name).__name__ == f"talos_ci.cli.{name}"
    assert set(MODULES) <= set(dir(entry))
    with pytest.raises(AttributeError):
        _ = entry.absent
