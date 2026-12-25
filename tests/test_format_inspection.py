import json

import pytest
from talos_ci import TalosRepository
from talos_ci._native import NativeRepo
from talos_ci.cli import formats as command
from talos_ci.cli.main import app
from talos_ci.formats import inspect_format
from typer.testing import CliRunner

SCENE = b'//Maya ASCII 2024 scene\nrequires maya "2024";\nfile -r "lib/bolt.ma";\n'
REPORT = {
    "schema": "talos.inspection.v1",
    "snapshot": "a" * 64,
    "path": "art/car.ma",
    "content_hash": "b" * 64,
    "size_bytes": 80,
    "artifact_kind": "generic.text",
    "format_id": "native/maya-ascii",
    "format_version": "2024",
    "candidates": ["native/maya-ascii"],
    "confidence": "confirmed",
    "status": "ok",
    "reader": {"id": "native/maya-ascii", "version": 1, "provider": "builtin"},
    "units": {"length": "cm"},
    "metadata": {
        "transforms": {"total": 9, "items": [f"n{i}" for i in range(9)]},
        "node_types": {"transform": 9},
        "connections": 0,
        "angle_unit": None,
    },
    "references": [
        {
            "role": "maya_scene",
            "name": "[red]bolt.ma",
            "state": "blocked",
            "path": None,
            "reason": "absolute",
        }
    ],
    "views": [],
    "warnings": [{"code": "blocked_reference", "message": "maya_scene '[red]bolt.ma'"}],
}


class Native:
    def __init__(self, report):
        self.report = report
        self.calls = []

    def inspect_format_json(self, path, rev):
        self.calls.append((path, rev))
        return json.dumps(self.report)


@pytest.fixture
def native(monkeypatch):
    native = Native(REPORT)
    monkeypatch.setattr(command, "_open_repo", lambda: TalosRepository(native))
    return native


def test_command_forwards_the_revision_and_emits_the_whole_report(native):
    result = CliRunner().invoke(app, ["inspect", "art/car.ma", "--rev", "v1", "--json"])
    assert result.exit_code == 0, result.output
    assert json.loads(result.output) == REPORT
    assert native.calls == [("art/car.ma", "v1")]


def test_text_output_shows_evidence_and_treats_names_literally(native):
    result = CliRunner().invoke(app, ["inspect", "art/car.ma"])
    assert result.exit_code == 0, result.output
    assert native.calls == [("art/car.ma", "HEAD")]
    for line in [
        "Format:     native/maya-ascii (confirmed)",
        "Version:    2024",
        "Length:     cm",
        "  transforms: 9 (n0, n1, n2, n3, n4, n5, n6, n7, and 1 more)",
        "  node_types: transform=9",
        "  connections: 0",
        "  blocked: [red]bolt.ma [maya_scene] (absolute)",
    ]:
        assert line in result.output.splitlines()
    assert "angle_unit" not in result.output


def test_unknown_files_are_a_normal_result(native):
    native.report = REPORT | {
        "format_id": None,
        "format_version": None,
        "candidates": [],
        "confidence": "unknown",
        "status": "unavailable",
        "units": {"length": None},
        "metadata": {},
        "references": [],
        "warnings": [],
    }
    result = CliRunner().invoke(app, ["inspect", "notes.bin"])
    assert result.exit_code == 0, result.output
    assert "Format:     unknown (unknown)" in result.output


def test_an_older_native_module_gives_a_clear_error():
    with pytest.raises(RuntimeError, match="newer TalosCI native module"):
        inspect_format(TalosRepository(object()), "car.ma")


@pytest.mark.skipif(
    not hasattr(NativeRepo, "inspect_format_json"),
    reason="the installed native module predates format inspection",
)
def test_reports_follow_the_snapshot_not_the_workspace(tmp_path, monkeypatch):
    repo = TalosRepository.init(tmp_path, offline=True)
    (tmp_path / "car.ma").write_bytes(SCENE)
    repo.add(["car.ma"])
    repo.commit("scene")
    (tmp_path / "car.ma").write_text("edited")
    report = inspect_format(repo, "car.ma")
    assert report["format_id"] == "native/maya-ascii"
    assert report["snapshot"] == repo.resolve_rev("HEAD")
    assert report["references"][0]["state"] == "missing"
    monkeypatch.chdir(tmp_path)
    result = CliRunner().invoke(app, ["inspect", "absent.ma"])
    assert result.exit_code == 1
    assert "error:" in result.stderr
