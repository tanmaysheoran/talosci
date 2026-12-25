import json
import shutil
import sys
from pathlib import Path

import pytest
import talos_ci

sys.path.insert(0, str(Path(__file__).parents[1] / "research/benchmarks"))
pytest.importorskip("uvicorn")
from hosted_pairs import history
from hosted_pairs.pairs import main, summarize

pytestmark = pytest.mark.skipif(not shutil.which("openssl"), reason="needs openssl")


def test_summary_reports_the_paired_ratio():
    result = summarize("old", "new", {"old": [10.0, 20.0, 40.0], "new": [11.0, 22.0, 44.0]})
    assert result["ratio"] == 1.1 and result["interval_95"] == [1.1, 1.1]
    assert result["median_ms"] == {"old": 20.0, "new": 22.0} and result["pairs"] == 3


@pytest.mark.parametrize("comparison", ["fetch", "group", "preflight"])
def test_each_comparison_runs_and_cleans_up(tmp_path, capsys, monkeypatch, comparison):
    monkeypatch.setenv("TALOS_CONFIG_DIR", str(tmp_path / "config"))
    monkeypatch.setenv("TALOS_TRANSFER_MODE", "auto")
    root = tmp_path / "measured"
    root.mkdir()
    shape = ["--pairs", "2", "--files", "3", "--size", "128"]
    assert main([comparison, *shape, "--root", str(root)]) == 0
    result = json.loads(capsys.readouterr().out)
    assert result["shape"] == [2, 3, 128] and not any(root.iterdir())
    if comparison == "fetch":
        assert result["pairs"] == 2 and result["requests"] == {"legacy": [6], "batch": [6]}
    else:
        assert result["push"]["pairs"] == result["repeat_push"]["pairs"] == 2


def test_history_compares_two_source_folders_with_concurrent_writers(
    tmp_path, capsys, monkeypatch
):
    monkeypatch.setenv("TALOS_CONFIG_DIR", str(tmp_path / "config"))
    source = str(Path(talos_ci.__file__).parents[1])
    root = tmp_path / "measured"
    root.mkdir()
    shape = {"commits": 6, "branches": 2, "files": 4, "size": 64, "writers": 2}
    options = [word for name, value in shape.items() for word in (f"--{name}", str(value))]
    trees = ["--before", source, "--after", source]
    assert history.main([*trees, *options, "--pairs", "2", "--root", str(root)]) == 0
    result = json.loads(capsys.readouterr().out)
    assert result["shape"] == shape and result["snapshots"] > shape["commits"]
    assert result["push"]["pairs"] == result["repeat"]["pairs"] == 2
    assert not any(root.iterdir())
    with pytest.raises(SystemExit):
        history.main([*trees, "--root", str(root), "--files", "3"])
