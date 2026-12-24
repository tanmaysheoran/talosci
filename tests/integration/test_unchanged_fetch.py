import json
import os
import re
import shlex
import sqlite3
import sys
from collections import Counter
from contextlib import closing, contextmanager
from types import SimpleNamespace

import httpx
import pytest
from fastapi.testclient import TestClient
from talos_ci import TalosRepository
from talos_ci._native import NativeRepo
from talos_ci.cli.main import app as cli_app
from talos_ci.remote import clone_remote, fetch_remote, push_remote
from talos_ci.remote.http import RemoteHttpError
from talos_ci.remote.unchanged import check_tip
from talos_ci.server import ServerSettings, create_app
from typer.testing import CliRunner

URL = "https://talos.test/wing"
REFS = ("GET", "/v1/repos/wing/refs")
USAGE = "use --check-tip REMOTE BRANCH without other fetch modes"
SSH_HELPER = """\
import json
import os
import sys
from talos_ci._native import serve_ssh

payload = sys.stdin.buffer.read()
with open(os.environ["TALOS_TEST_SSH_LOG"], "a") as log:
    print(json.loads(payload.split(b"\\n", 1)[0])["op"], file=log)
sys.stdout.buffer.write(serve_ssh(os.environ["TALOS_TEST_SSH_ROOT"], payload))
"""


class RecordingClient:
    def __init__(self, inner):
        self.inner = inner
        self.calls = []
        self.during = None

    @contextmanager
    def stream(self, method, url, **kwargs):
        self.calls.append((method, httpx.URL(url).path))
        with self.inner.stream(method, url, **kwargs) as response:
            if self.during is not None:
                self.during()
            yield response

    def request(self, method, url, **kwargs):
        self.calls.append((method, httpx.URL(url).path))
        response = self.inner.request(method, url, **kwargs)
        if self.during is not None:
            self.during()
        return response


def _commit(repo, files, message="snapshot", **options):
    for name, data in files.items():
        (repo.root / name).write_bytes(data)
    repo.add(sorted(files), **options)
    return repo.commit(message)


def _seed(path):
    repo = TalosRepository.init(path)
    first = _commit(repo, {"a.txt": b"one\n", "b.bin": bytes(range(256)) * 200}, "first")
    return repo, first, _commit(repo, {"a.txt": b"two\n"}, "second")


def _expected(status, expected, observed, branch="main"):
    return {
        "status": status,
        "verified": False,
        "remote": "origin",
        "branch": branch,
        "expected": expected,
        "observed": observed,
    }


def _chunk_files(repo):
    return sorted((repo.root / ".talos/store/chunks").rglob("*.chk"))


def _state(repo):
    root = repo.root / ".talos"
    files = {
        str(path.relative_to(root)): path.read_bytes()
        for path in root.rglob("*")
        if path.is_file() and ".sqlite" not in path.name
    }
    for name in ("index.sqlite", "audit/ledger.sqlite"):
        with closing(sqlite3.connect(root / name)) as db:
            files[name] = list(db.iterdump())
    return files


@pytest.fixture
def hosted(tmp_path, monkeypatch):
    app = create_app(ServerSettings(data_dir=tmp_path / "data", accounts_enabled=True))
    accounts = app.state.accounts
    accounts.add_user("reader", "a safe password")
    token = accounts.issue_token("reader", "sync")["token"]
    server, first, tip = _seed(tmp_path / "data/repos/wing")
    with accounts.connect() as db:
        db.execute("INSERT INTO repo_members VALUES ('wing', 'reader', 'read')")
    monkeypatch.setattr("talos_ci.remote.http.credentials", lambda: {"https://talos.test": token})
    client = RecordingClient(TestClient(app, base_url="https://talos.test"))
    peer, _ = clone_remote(URL, tmp_path / "peer", s3_client=client)
    client.calls.clear()
    return SimpleNamespace(
        server=server, peer=peer, client=client, first=first, tip=tip, accounts=accounts
    )


@pytest.fixture(params=["file", "ssh"])
def native(request, tmp_path, monkeypatch):
    seed, first, tip = _seed(tmp_path / "seed")
    remote = tmp_path / "storage"
    seed.remote_add("origin", str(remote))
    push_remote(seed)
    peer, _ = clone_remote(str(remote), tmp_path / "peer")
    log = tmp_path / "ssh-requests"
    if request.param == "ssh":
        helper = tmp_path / "ssh_helper.py"
        helper.write_text(SSH_HELPER)
        command = tmp_path / "ssh"
        command.write_text(
            f"#!/bin/sh\nexec {shlex.quote(sys.executable)} {shlex.quote(str(helper))}\n"
        )
        command.chmod(0o700)
        monkeypatch.setenv("PATH", f"{tmp_path}{os.pathsep}{os.environ['PATH']}")
        monkeypatch.setenv("TALOS_TEST_SSH_ROOT", str(remote))
        monkeypatch.setenv("TALOS_TEST_SSH_LOG", str(log))
        peer.remote_add("origin", f"ssh://test{remote}")
    return SimpleNamespace(
        seed=seed, peer=peer, remote=remote, first=first, tip=tip, kind=request.param, log=log
    )


def test_hosted_check_reads_one_ref_and_writes_nothing(hosted):
    before = _state(hosted.peer)
    result = check_tip(hosted.peer, "origin", "main", client=hosted.client)
    assert result == _expected("same", hosted.tip, hosted.tip)
    assert hosted.client.calls == [REFS]

    advanced = _commit(hosted.server, {"a.txt": b"three\n"})
    result = check_tip(hosted.peer, "origin", "refs/heads/main", client=hosted.client)
    assert result == _expected("different", hosted.tip, advanced)

    hosted.server.branch_create("feature/flap")
    result = check_tip(hosted.peer, "origin", "feature/flap", client=hosted.client)
    assert result == _expected("untracked", None, advanced, "feature/flap")

    with pytest.raises(RemoteHttpError) as caught:
        check_tip(hosted.peer, "origin", "absent", client=hosted.client)
    assert caught.value.status_code == 404
    assert hosted.client.calls == [REFS] * 4
    assert _state(hosted.peer) == before


def test_native_check_reads_one_ref_and_writes_nothing(native):
    before = _state(native.peer)
    assert check_tip(native.peer, "origin", "main") == _expected("same", native.tip, native.tip)
    if native.kind == "ssh":
        assert native.log.read_text().splitlines() == ["get_ref"]

    advanced = _commit(native.seed, {"a.txt": b"three\n"})
    push_remote(native.seed)
    assert check_tip(native.peer, "origin", "main") == _expected("different", native.tip, advanced)
    native.seed.branch_create("topic")
    push_remote(native.seed, branch="topic")
    result = check_tip(native.peer, "origin", "topic")
    assert result == _expected("untracked", None, advanced, "topic")
    with pytest.raises(RuntimeError, match="ref not found: origin/absent"):
        check_tip(native.peer, "origin", "absent")
    if native.kind == "ssh":
        assert native.log.read_text().splitlines() == ["get_ref"] * 4
    assert _state(native.peer) == before


def test_check_uses_the_remote_branch_name_not_the_local_upstream(hosted):
    peer = hosted.peer
    peer.branch_create("local")
    peer.checkout("local")
    peer.branch_set_upstream("local", "origin", "main")
    _commit(peer, {"a.txt": b"local work\n"})
    result = check_tip(peer, "origin", "main", client=hosted.client)
    assert result == _expected("same", hosted.tip, hosted.tip)
    assert peer.get_ref("refs/remotes/origin/local") is None


@pytest.mark.parametrize(
    ("url", "remote", "branch", "message"),
    [
        (URL, "missing", "main", "Unknown remote"),
        (URL, URL, "main", "Unknown remote"),
        (URL, "origin", "", "Invalid remote ref"),
        (URL, "origin", "../main", "Invalid remote ref"),
        (URL, "origin", "two words", "Invalid remote ref"),
        (URL, "origin", "main.lock", "Invalid remote ref"),
        ("s3://bucket/project", "origin", "main", "does not support this 's3' remote"),
        ("custom://host/project", "origin", "main", "does not support this 'custom' remote"),
        ("http://talos.example/wing", "origin", "main", "HTTPS outside localhost"),
    ],
)
def test_unsupported_requests_stop_before_the_network(hosted, url, remote, branch, message):
    hosted.peer.remote_add("origin", url)
    with pytest.raises(ValueError, match=message):
        check_tip(hosted.peer, remote, branch, client=hosted.client)
    assert not hosted.client.calls


@pytest.mark.parametrize(
    ("scheme", "url"), [("https", URL), ("ssh", "ssh://host/path"), ("file", "/srv/cas")]
)
def test_replaced_backends_are_refused_without_loading_them(hosted, distributions, scheme, url):
    module = f"replacement_{scheme}_backend"
    distributions.install(
        f"replacement_{scheme}",
        {"talos_ci.remote_backends": {scheme: f"{module}:Backend"}},
        {module: "raise AssertionError('plugin loaded')\n"},
    )
    hosted.peer.remote_add("origin", url)
    with pytest.raises(ValueError, match=f"does not support this '{scheme}' remote"):
        check_tip(hosted.peer, "origin", "main", client=hosted.client)
    assert module not in sys.modules
    assert not hosted.client.calls


@pytest.mark.parametrize("url", [URL, "ssh://host/path"])
def test_offline_policy_applies_before_credentials_and_network(tmp_path, monkeypatch, url):
    def unexpected(*_args, **_kwargs):
        raise AssertionError("offline check reached the transport")

    monkeypatch.setattr("talos_ci.remote.http.credentials", unexpected)
    repo = TalosRepository.init(tmp_path / "offline", offline=True)
    repo.remote_add("origin", url)
    client = SimpleNamespace(request=unexpected)
    with pytest.raises(RuntimeError, match="refusing network remote"):
        check_tip(repo, "origin", "main", client=client)


def test_missing_login_stops_before_the_network(hosted, monkeypatch):
    monkeypatch.setattr("talos_ci.remote.http.credentials", dict)
    with pytest.raises(ValueError, match="talos login"):
        check_tip(hosted.peer, "origin", "main", client=hosted.client)
    assert not hosted.client.calls


@pytest.mark.parametrize(
    ("reply", "error"),
    [
        (httpx.Response(307, headers={"location": "https://elsewhere.test/refs"}), RemoteHttpError),
        (httpx.Response(401, json={"detail": "Log in to continue."}), RemoteHttpError),
        (httpx.Response(503, content=b"busy"), RemoteHttpError),
        (httpx.Response(200, content=b"not json"), RuntimeError),
        (httpx.Response(200, content=b" " * 16385), RuntimeError),
        (httpx.Response(200, headers={"content-encoding": "other"}), RuntimeError),
        (httpx.Response(200, json=["target"]), RuntimeError),
        (httpx.Response(200, json={}), RuntimeError),
        (httpx.Response(200, json={"target": None}), ValueError),
        (httpx.Response(200, json={"target": "A" * 64}), ValueError),
    ],
)
def test_redirects_and_bad_replies_are_errors(hosted, reply, error):
    requests = []

    def respond(request):
        requests.append(request.url.host)
        return reply

    before = _state(hosted.peer)
    transport = httpx.MockTransport(respond)
    with (
        httpx.Client(transport=transport, follow_redirects=True) as client,
        pytest.raises(error),
    ):
        check_tip(hosted.peer, "origin", "main", client=client)
    assert requests == ["talos.test"]
    assert _state(hosted.peer) == before


@pytest.mark.parametrize("change", ["tracking", "remote"])
def test_a_local_change_during_the_request_is_not_reported_as_a_result(hosted, change):
    def interfere():
        if change == "tracking":
            hosted.peer.set_remote_ref("origin", "main", hosted.first)
        else:
            hosted.peer.remote_add("origin", "https://talos.test/other")

    hosted.client.during = interfere
    with pytest.raises(RuntimeError, match="changed during the tip check"):
        check_tip(hosted.peer, "origin", "main", client=hosted.client)
    assert hosted.client.calls == [REFS]


def test_revoked_membership_refuses_observation_and_fetch(hosted):
    with hosted.accounts.connect() as db:
        db.execute("DELETE FROM repo_members")
    for request in (
        lambda: check_tip(hosted.peer, "origin", "main", client=hosted.client),
        lambda: fetch_remote(hosted.peer, "origin", branch="main", s3_client=hosted.client),
    ):
        with pytest.raises(RemoteHttpError) as caught:
            request()
        assert caught.value.status_code == 403
    assert hosted.peer.get_ref("refs/remotes/origin/main") == hosted.tip


def test_hosted_discovery_supplies_the_tip_only_within_this_fetch(hosted):
    client = hosted.client
    hosted.server.branch_create("experiment")
    metadata = ("GET", "/v1/repos/wing")
    for count in (1, 2):
        report = fetch_remote(hosted.peer, all_remotes=True, s3_client=client)
        assert {row["branch"] for row in report["reports"]} == {"main", "experiment"}
        assert not any(row["bytes_transferred"] for row in report["reports"])
        assert client.calls == [metadata] * count
    assert hosted.peer.get_ref("refs/remotes/origin/experiment") == hosted.tip
    assert not check_tip(hosted.peer, "origin", "main", client=client)["verified"]
    assert client.calls == [metadata, metadata, REFS]


def test_discovery_cannot_replace_tracking_moved_during_the_request(hosted):
    peer = hosted.peer
    peer.set_remote_ref("origin", "main", hosted.first)

    def move():
        peer.set_remote_ref("origin", "main", hosted.tip)

    hosted.client.during = move
    with pytest.raises(RuntimeError, match="changed during fetch"):
        fetch_remote(peer, "origin", s3_client=hosted.client)
    assert hosted.client.calls == [("GET", "/v1/repos/wing")]
    assert peer.get_ref("refs/remotes/origin/main") == hosted.tip


def test_legacy_noop_fetch_confirms_everything_without_payload_requests(hosted, monkeypatch):
    monkeypatch.setenv("TALOS_TRANSFER_MODE", "legacy")
    peer = hosted.peer
    (peer.root / "a.txt").write_bytes(b"unsaved edit\n")
    inventory = peer.collect_sync_inventory(hosted.tip)
    exports, indexed, recorded = Counter(), [], []
    confirmed = {"chunk": set(), "layout": set(), "object": set()}
    export = TalosRepository.export_raw_blob
    confirm = TalosRepository._confirm_raw_blobs
    index = TalosRepository.index_imported_snapshot
    record = TalosRepository.record_remote_ref

    def count_export(repo, kind, hash_id):
        exports[kind] += 1
        return export(repo, kind, hash_id)

    def count_confirm(repo, kind, hash_ids):
        hash_ids = list(hash_ids)
        confirmed[kind].update(hash_ids)
        return confirm(repo, kind, hash_ids)

    def count_index(repo, hash_id):
        indexed.append(hash_id)
        return index(repo, hash_id)

    def count_record(repo, *args):
        recorded.append(args)
        return record(repo, *args)

    monkeypatch.setattr(TalosRepository, "export_raw_blob", count_export)
    monkeypatch.setattr(TalosRepository, "_confirm_raw_blobs", count_confirm)
    monkeypatch.setattr(TalosRepository, "index_imported_snapshot", count_index)
    monkeypatch.setattr(TalosRepository, "record_remote_ref", count_record)
    (report,) = fetch_remote(peer, "origin", branch="main", s3_client=hosted.client)["reports"]

    assert hosted.client.calls == [REFS]
    assert exports["chunk"] == 0
    assert exports["object"] == len(inventory["objects"])
    assert report["objects_skipped"] == len(inventory["objects"]) + 1
    assert confirmed == {kind: set(inventory[kind + "s"]) for kind in confirmed}
    assert sorted(indexed) == sorted(inventory["snapshots"])
    assert recorded == [("origin", "main", hosted.tip, hosted.tip)]
    assert report["bytes_transferred"] == 0
    assert report["chunks_skipped"] == len(inventory["chunks"])
    assert peer.get_ref("refs/heads/main") == hosted.tip
    assert (peer.root / "a.txt").read_bytes() == b"unsaved edit\n"


def _assert_repair(peer, tip, client=None):
    files = _chunk_files(peer)
    contents = {path: path.read_bytes() for path in files}
    for path in files:
        path.unlink()
    result = check_tip(peer, "origin", "main", client=client)
    assert result == _expected("same", tip, tip)
    assert not _chunk_files(peer)
    (report,) = fetch_remote(peer, "origin", branch="main", s3_client=client)["reports"]
    assert report["chunks_transferred"] == len(files)
    assert {path: path.read_bytes() for path in _chunk_files(peer)} == contents

    damaged = files[0]
    garbage = b"\0" * len(contents[damaged])
    damaged.unlink()
    damaged.write_bytes(garbage)
    assert check_tip(peer, "origin", "main", client=client)["verified"] is False
    with pytest.raises(RuntimeError):
        fetch_remote(peer, "origin", branch="main", s3_client=client)
    assert damaged.read_bytes() == garbage
    assert peer.get_ref("refs/remotes/origin/main") == tip
    damaged.unlink()
    fetch_remote(peer, "origin", branch="main", s3_client=client)
    assert damaged.read_bytes() == contents[damaged]


def test_hosted_equal_tip_fetch_repairs_absence_and_refuses_corruption(hosted):
    _assert_repair(hosted.peer, hosted.tip, hosted.client)


def test_native_equal_tip_fetch_repairs_absence_and_refuses_corruption(native):
    _assert_repair(native.peer, native.tip)


def test_equal_tip_fetch_honors_changed_hydration(hosted, tmp_path):
    tip = _commit(hosted.server, {"mesh.txt": b"heavy contents"}, lazy=True)
    lazy, _ = clone_remote(URL, tmp_path / "lazy", lazy=True, s3_client=hosted.client)
    (chunk,) = lazy.collect_sync_inventory(tip)["lazy_chunks"]
    options = {"branch": "main", "s3_client": hosted.client}
    (report,) = fetch_remote(lazy, "origin", lazy=True, **options)["reports"]
    assert report["lazy_chunks_deferred"] == 1
    result = check_tip(lazy, "origin", "main", client=hosted.client)
    assert result == _expected("same", tip, tip)
    assert not lazy.has_raw_blob("chunk", chunk)
    (report,) = fetch_remote(lazy, "origin", **options)["reports"]
    assert report["chunks_transferred"] == 1
    assert lazy.has_raw_blob("chunk", chunk)


def test_interrupted_completion_keeps_promises_until_an_equal_tip_retry(tmp_path):
    seed, _, tip = _seed(tmp_path / "seed")
    remote = tmp_path / "storage"
    seed.remote_add("origin", str(remote))
    push_remote(seed)
    NativeRepo.clone_subset_json(str(remote), str(tmp_path / "partial"), "main", 1, True)
    peer = TalosRepository.open(tmp_path / "partial")
    promises = peer.root / ".talos/promises-v1.json"
    before = json.loads(promises.read_text())
    assert before["chunks"] and before["parents"]
    assert check_tip(peer, "origin", "main") == _expected("same", tip, tip)
    assert json.loads(promises.read_text()) == before

    chunk = before["chunks"][-1]
    source = remote / "chunks" / chunk[:2] / chunk
    payload = source.read_bytes()
    source.unlink()
    with pytest.raises(RuntimeError):
        peer._native.fetch_subset_json("origin", "main", None, False, False)
    assert json.loads(promises.read_text()) == before
    assert peer.get_ref("refs/remotes/origin/main") == tip

    source.write_bytes(payload)
    peer._native.fetch_subset_json("origin", "main", None, False, False)
    after = json.loads(promises.read_text())
    assert not after["chunks"] and not after["parents"]
    assert peer.has_raw_blob("chunk", chunk)


@pytest.mark.parametrize("race", [False, True])
def test_equal_branch_does_not_skip_tags_or_prune(tmp_path, monkeypatch, race):
    seed, first, tip = _seed(tmp_path / "seed")
    remote = tmp_path / "storage"
    seed.remote_add("origin", str(remote))
    push_remote(seed)
    seed.branch_create("temp")
    push_remote(seed, branch="temp")
    peer, _ = clone_remote(str(remote), tmp_path / "peer")
    fetch_remote(peer, "origin")
    (remote / "refs/heads/temp").unlink()
    seed.tag_create("baseline", tip, message="Checked geometry")
    push_remote(seed, tags=True)
    listed = TalosRepository.remote_tracking_refs

    def read_then_move(repo, name):
        refs = listed(repo, name)
        repo.set_remote_ref(name, "temp", first)
        return refs

    if race:
        monkeypatch.setattr(TalosRepository, "remote_tracking_refs", read_then_move)
    report = fetch_remote(peer, "origin", branch="main", prune=True, tags=True)
    assert [item["snapshot_id"] for item in report["reports"]] == [tip]
    assert peer.tag_list() == seed.tag_list()
    assert report["pruned"] == ([] if race else ["origin/temp"])
    assert peer.get_ref("refs/remotes/origin/temp") == (first if race else None)


def test_cli_check_tip_reports_an_unverified_observation(native, cli):
    command = ("fetch", "--check-tip", "origin", "main")
    before = _state(native.peer)
    result = json.loads(cli(native.peer.root, *command, "--json"))
    assert result == _expected("same", native.tip, native.tip)
    text = " ".join(cli(native.peer.root, *command).split())
    assert "origin/main" in text and "not verified" in text.lower()

    advanced = _commit(native.seed, {"a.txt": b"three\n"})
    push_remote(native.seed)
    result = json.loads(cli(native.peer.root, *command, "--json"))
    assert result == _expected("different", native.tip, advanced)
    text = " ".join(cli(native.peer.root, *command).split())
    assert "talos fetch origin main" in text and "Fetched" not in text
    assert _state(native.peer) == before


def test_cli_check_tip_respects_offline_mode(tmp_path, cli):
    repo = TalosRepository.init(tmp_path / "offline", offline=True)
    repo.remote_add("origin", URL)
    cli(repo.root, "fetch", "--check-tip", "origin", "main", error="refusing network remote")


@pytest.mark.parametrize(
    "arguments",
    [
        [],
        ["origin"],
        ["origin", "main", "--all"],
        ["origin", "main", "--prune"],
        ["origin", "main", "--lazy"],
        ["origin", "main", "--tags"],
        ["origin", "main", "--deepen", "1"],
        ["origin", "main", "--unshallow"],
    ],
)
def test_cli_check_tip_refuses_other_fetch_modes(tmp_path, monkeypatch, arguments):
    repo = TalosRepository.init(tmp_path / "repo")
    repo.remote_add("origin", str(tmp_path / "missing"))
    monkeypatch.chdir(repo.root)
    monkeypatch.setenv("TALOS_NO_UPDATE_CHECK", "1")
    result = CliRunner().invoke(cli_app, ["fetch", "--check-tip", *arguments])
    assert result.exit_code == 2, result.output
    plain = re.sub(r"\x1b\[[0-9;]*m", "", result.output)
    assert USAGE in " ".join(re.sub(r"[│╭╮╰╯─]", " ", plain).split())
