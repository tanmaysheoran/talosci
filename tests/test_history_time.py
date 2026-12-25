"""History order, cutoffs and displayed times across offsets and viewer time zones."""

import json
import os
import shutil
import subprocess
import sys
import time

import pytest
from fastapi.testclient import TestClient
from talos_ci import TalosRepository
from talos_ci.server import ServerSettings, create_app
from talos_ci.timestamps import UNRECORDED, TimeZoneView, format_timestamp

ZONES = ("UTC", "Asia/Kolkata", "America/Los_Angeles", "Pacific/Auckland")
WRITE = {"X-Talos-Request": "1"}
OFFSET = "X-Talos-UTC-Offset"


@pytest.fixture
def talos(tmp_path):
    config = tmp_path / "config"

    def run(cwd, *args, zone="UTC", code=0):
        env = {
            **os.environ,
            "TZ": zone,
            "TALOS_CONFIG_DIR": str(config),
            "TALOS_NO_UPDATE_CHECK": "1",
            "TALOS_AUTHOR": "Priya <priya@example.com>",
            "COLUMNS": "200",
            "NO_COLOR": "1",
        }
        result = subprocess.run(
            [sys.executable, "-m", "talos_ci.cli.main", *map(str, args)],
            cwd=cwd, env=env, capture_output=True, text=True, check=False,
        )
        assert result.returncode == code, result.stdout + result.stderr
        return result.stdout + result.stderr if code else result.stdout

    return run


@pytest.fixture
def imported(tmp_path, talos):
    if not shutil.which("git"):
        pytest.skip("needs Git")
    source = tmp_path / "source"
    source.mkdir()

    def git(*args, when=None):
        env = {**os.environ, "GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_SYSTEM": os.devnull}
        if when:
            env |= {"GIT_AUTHOR_DATE": when, "GIT_COMMITTER_DATE": when}
        return subprocess.run(
            ["git", "-c", "user.name=Test", "-c", "user.email=test@example.org", *args],
            cwd=source, env=env, check=True, capture_output=True, text=True,
        ).stdout.strip()

    git("init", "-q", "-b", "main")
    for name, when in (
        ("base", "2026-12-20T00:00:00+0000"),
        ("pune", "2026-12-24T14:30:00+0530"),
        ("seattle", "2026-12-24T02:00:00-0800"),
    ):
        (source / "a.txt").write_text(name)
        git("add", "a.txt")
        git("commit", "-q", "-m", name, when=when)
    root = tmp_path / "talos"
    talos(tmp_path, "git", "import", source, root)
    return root, git


def test_every_viewer_sees_the_same_order_and_filter(imported, talos):
    root, _ = imported
    for zone in ZONES:
        entries = json.loads(talos(root, "log", "--json", zone=zone))
        assert [entry["message"].strip() for entry in entries] == ["seattle", "pune", "base"]
        for since, expected in (
            ("2026-12-24", ["seattle", "pune"]),
            ("2026-12-24T09:30:00Z", ["seattle"]),
            ("2026-12-24T15:00:00+05:30", ["seattle"]),
            ("2026-12-24T01:30:00-08:00", ["seattle"]),
            ("2026-12", ["seattle", "pune", "base"]),
        ):
            entries = json.loads(talos(root, "log", "--json", "--since", since, zone=zone))
            assert [entry["message"].strip() for entry in entries] == expected, (zone, since)
    assert "invalid date 'soon'" in talos(root, "log", "--since", "soon", code=1)


def test_views_show_explicit_offsets(imported, talos):
    root, _ = imported
    local = talos(root, "log", zone="America/Los_Angeles")
    assert "2026-12-24 01:00:00 -08:00" in local and "+05:30" not in local
    utc = talos(root, "log", "--time", "utc", zone="Asia/Kolkata")
    assert "2026-12-24 09:00:00 +00:00" in utc and UNRECORDED not in utc
    author = talos(root, "log", "--time", "author", zone="Pacific/Auckland")
    assert "2026-12-24 14:30:00 +05:30" in author and "2026-12-24 02:00:00 -08:00" in author
    assert f"2026-12-20 00:00:00 +00:00 ({UNRECORDED})" in author
    assert "Date:   2026-12-24 15:30:00 +05:30" in talos(root, "show", zone="Asia/Kolkata")
    stored = json.loads(talos(root, "show", "--json", zone="Asia/Kolkata"))
    assert stored["snapshot"]["timestamp"] == "2026-12-24T02:00:00-08:00"


def test_viewing_keeps_identities_and_git_offsets(imported, talos, tmp_path):
    root, git = imported
    before = [entry["id"] for entry in json.loads(talos(root, "log", "--json"))]
    for zone in ZONES:
        talos(root, "log", "--time", "author", zone=zone)
    assert [entry["id"] for entry in json.loads(talos(root, "log", "--json"))] == before
    talos(root, "audit", "verify")
    exported = tmp_path / "exported"
    talos(root, "git", "export", exported, zone="Asia/Kolkata")
    dates = subprocess.check_output(["git", "log", "--format=%aI", "main"], cwd=exported, text=True)
    assert dates == git("log", "--format=%aI") + "\n"


def test_daylight_saving_changes_follow_the_instant(monkeypatch):
    monkeypatch.setenv("TZ", "America/New_York")
    time.tzset()
    try:
        for stored, shown in (
            ("2026-03-08T06:59:59+00:00", "2026-03-08 01:59:59 -05:00"),
            ("2026-03-08T07:00:00+00:00", "2026-03-08 03:00:00 -04:00"),
            ("2026-11-01T05:30:00.123456789+00:00", "2026-11-01 01:30:00 -04:00"),
            ("2026-11-01T06:30:00Z", "2026-11-01 01:30:00 -05:00"),
        ):
            assert format_timestamp(stored) == shown
    finally:
        monkeypatch.undo()
        time.tzset()


def test_unreadable_times_are_shown_as_stored():
    for value in ("", "last tuesday", "2026-12-24T09:00:00"):
        for view in TimeZoneView:
            assert format_timestamp(value, view) == value


def test_own_commits_record_the_local_offset_until_switched_off(tmp_path, talos):
    root = tmp_path / "work"
    talos(tmp_path, "init", root, "--offline")

    def commit(text, *args):
        (root / "a.txt").write_text(text)
        talos(root, "add", "a.txt", zone="Asia/Kolkata")
        talos(root, "commit", "-m", text, *args, zone="Asia/Kolkata")
        return json.loads(talos(root, "log", "--json", "-n", 1))[0]["timestamp"]

    assert commit("default").endswith("+05:30")
    talos(root, "config", "--global", "history.record_offset", "false")
    assert commit("private").endswith("+00:00")
    talos(root, "config", "history.record_offset", "true")
    assert commit("someone else", "--author", "Bob <bob@example.com>").endswith("+00:00")
    assert commit("mine again").endswith("+05:30")
    talos(root, "commit", "--amend", "-m", "amended", zone="America/Los_Angeles")
    amended = json.loads(talos(root, "log", "--json", "-n", 1))[0]["timestamp"]
    assert amended[-6:] in {"-08:00", "-07:00"}
    talos(root, "config", "history.record_offset", "false")
    assert commit("off here").endswith("+00:00")
    messages = [entry["message"] for entry in json.loads(talos(root, "log", "--json"))]
    assert messages == ["off here", "amended", "someone else", "private", "default"]
    talos(root, "audit", "verify")
    talos(root, "fsck")


@pytest.fixture
def hosted(tmp_path, monkeypatch):
    monkeypatch.setenv("TALOS_CONFIG_DIR", str(tmp_path / "server-config"))
    app = create_app(ServerSettings(data_dir=tmp_path / "data", accounts_enabled=True))
    app.state.accounts.add_user("priya", "a safe password", admin=True)
    with TestClient(app, base_url="https://talos.test", headers=WRITE) as client:
        login = {"username": "priya", "password": "a safe password"}
        assert client.post("/api/session", json=login).status_code == 200
        assert client.post("/api/projects", json={"name": "wing"}).status_code == 201
        yield client, tmp_path


def test_hosted_snapshots_use_the_authors_offset_and_never_the_servers(hosted, monkeypatch):
    client, _ = hosted
    monkeypatch.setenv("TZ", "Pacific/Auckland")
    monkeypatch.setenv("TALOS_AUTHOR", "priya")
    time.tzset()
    base = "/api/repos/wing"
    text = iter(range(100))

    def newest(branch="main"):
        return client.get(f"{base}/snapshots", params={"branch": branch}).json()["snapshots"][0]

    def commit(branch, parent, offset=None, code=201):
        path = f"{branch}.txt"
        response = client.post(
            f"{base}/commits",
            json={"branch": branch, "parent": parent, "message": branch,
                  "changes": [{"path": path, "text": f"{next(text)}\n"}]},
            headers={} if offset is None else {OFFSET: offset},
        )
        assert response.status_code == code, response.text
        return response.json().get("snapshot_id")

    try:
        tip = None
        for offset, expected in ((None, "+00:00"), ("330", "+05:30"), ("-480", "-08:00")):
            tip = commit("main", tip, offset)
            stored = client.get(f"{base}/snapshots", params={"branch": tip}).json()["snapshots"][0]
            assert stored["id"] == tip and stored["author"] == "priya"
            assert stored["timestamp"].endswith(expected)

        def upload(offset):
            return client.post(
                f"{base}/uploads", headers={OFFSET: offset},
                data={"branch": "main", "parent": tip, "message": "Upload"},
                files={"files[]": ("b.txt", b"b\n")},
            )

        for offset in ("soon", "841", "-841", "", "+330", "3.5"):
            assert upload(offset).status_code == 400, offset
            commit("main", tip, offset, code=400)
        uploaded = upload("345")
        assert uploaded.status_code == 201, uploaded.text
        tip = uploaded.json()["snapshot_id"]
        assert newest()["timestamp"].endswith("+05:45")

        for name, strategy, offset, expected in (
            ("one", "no-ff", "330", "+05:30"), ("two", "squash", "-210", "-03:30"),
            ("three", "no-ff", None, "+00:00"),
        ):
            assert client.post(f"{base}/branches", json={"name": name, "start": "main"}).is_success
            commit(name, client.get(f"{base}/snapshots", params={"branch": "main"}).json()["snapshots"][0]["id"], "0")
            merged = client.post(
                f"{base}/merge", json={"branch": "main", "source": name, "strategy": strategy},
                headers={} if offset is None else {OFFSET: offset},
            )
            assert merged.status_code == 200, merged.text
            latest = client.get(f"{base}/snapshots", params={"branch": "main"}).json()["snapshots"][0]
            assert latest["timestamp"].endswith(expected), (name, latest)
    finally:
        monkeypatch.undo()
        time.tzset()


def test_hosted_and_local_cutoffs_agree(hosted):
    client, tmp_path = hosted
    body = {"branch": "main", "parent": None, "message": "first",
            "changes": [{"path": "a.txt", "text": "1\n"}]}
    created = client.post("/api/repos/wing/commits", json=body, headers={OFFSET: "330"})
    assert created.status_code == 201
    project = next((tmp_path / "data").rglob(".talos")).parent
    local = TalosRepository.open(project)
    stamp = local.log()[0]["timestamp"]
    for since in (stamp, stamp[:4], "2999-01-01", "2999-01-01T00:00:00-08:00"):
        expected = [entry["id"] for entry in local.log(since=since)]
        shown = client.get("/api/repos/wing/snapshots", params={"since": since}).json()
        assert [entry["id"] for entry in shown["snapshots"]] == expected
    assert client.get("/api/repos/wing/snapshots", params={"since": "soon"}).status_code == 422
