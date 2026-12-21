import pytest
from talos_ci.cli.main import app
from typer.testing import CliRunner


@pytest.fixture
def cli(monkeypatch):
    monkeypatch.setenv("TALOS_NO_UPDATE_CHECK", "1")
    runner = CliRunner()

    def run(cwd, *args, error=None):
        monkeypatch.chdir(cwd)
        result = runner.invoke(app, list(map(str, args)))
        if error is not None:
            assert result.exit_code != 0, result.output
            assert error in result.output, result.output
        else:
            assert result.exit_code == 0, (result.output, result.exception)
        return result.stdout

    return run
