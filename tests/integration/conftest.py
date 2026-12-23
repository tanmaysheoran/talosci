import os

import pytest
from talos_ci import StorageDurabilityError, TalosRepository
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


@pytest.fixture
def storage_failure(tmp_path):
    if not hasattr(os, "geteuid") or os.geteuid() == 0:
        pytest.skip("Needs enforced file permissions")
    repo = TalosRepository.init(tmp_path / "broken")
    (repo.root / "a.txt").write_text("one\n")
    objects = repo.root / ".talos/store/objects"
    objects.chmod(0o500)
    try:
        with pytest.raises(StorageDurabilityError) as caught:
            repo.add(["a.txt"])
    finally:
        objects.chmod(0o700)
    return caught.value
