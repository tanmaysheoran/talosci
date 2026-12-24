from pathlib import Path

import httpx
import pytest
from talos_ci import TalosRepository
from talos_ci.remote import clone_remote, fetch_remote, pull_remote, push_remote
from talos_ci.remote.http import save_credential
from test_batch_publication import URL, _client, _source
from test_transfer_tls import hosted, serve_tls


@pytest.mark.parametrize(
    ("server", "client_mode", "upload", "download"),
    [
        (None, None, True, True),
        ("", None, False, False),
        ("batch-probe-v1,batch-read-v1", None, False, True),
        (None, "legacy", False, False),
    ],
)
def test_default_https_sync(tmp_path, monkeypatch, server, client_mode, upload, download):
    monkeypatch.setenv("TALOS_CONFIG_DIR", str(tmp_path / "config"))
    for name, value in (
        ("TALOS_TRANSFER_CAPABILITIES", server),
        ("TALOS_TRANSFER_MODE", client_mode),
    ):
        if value is None:
            monkeypatch.delenv(name, raising=False)
        else:
            monkeypatch.setenv(name, value)
    app, token, remote = hosted(tmp_path / "server")
    paths = []
    with (
        serve_tls(tmp_path, app) as (url, context),
        httpx.Client(verify=context, trust_env=False) as client,
    ):
        client.event_hooks["request"].append(lambda req: paths.append(req.url.path))
        save_credential(url, token)
        source = TalosRepository.init(tmp_path / "source")
        source.remote_add("origin", url)
        (source.root / "wing").write_bytes(b"verified bytes")
        source.add(["wing"])
        tip = source.commit("first")
        push_remote(source, s3_client=client)
        assert ("/v1/repos/wing/transfer/write" in paths) is upload
        assert ("/v1/repos/wing/transfer/probe" in paths) is upload
        assert remote.get_ref("refs/heads/main") == tip
        paths.clear()
        dest, report = clone_remote(url, tmp_path / "dest", s3_client=client)
        assert ("/v1/repos/wing/transfer/read" in paths) is download
        assert report["snapshot_id"] == tip
        assert (dest.root / "wing").read_bytes() == b"verified bytes"
        paths.clear()
        (dest.root / "wing").write_bytes(b"local edit")
        (repeat,) = fetch_remote(dest, "origin", branch="main", s3_client=client)["reports"]
        if download:
            assert paths == ["/v1/repos/wing"]
        assert repeat["snapshot_id"] == tip
        assert repeat["bytes_transferred"] == 0
        assert (dest.root / "wing").read_bytes() == b"local edit"
        assert remote.audit_verify()["valid"] and dest.audit_verify()["valid"]


@pytest.mark.parametrize("race", ["sentinel", "replacement", "symlink", "new"])
def test_clone_cannot_publish_over_a_changed_destination(tmp_path, monkeypatch, race):
    client, _, _ = _client(tmp_path, monkeypatch)
    source, _ = _source(tmp_path / "src")
    push_remote(source, s3_client=client)
    dest = tmp_path / "target"
    if race != "new":
        dest.mkdir()
    touched = False

    def change(request):
        nonlocal touched
        if not touched and request.url.path.endswith("/transfer/read"):
            touched = True
            if race == "sentinel":
                (dest / "user").write_text("kept")
            elif race == "new":
                dest.mkdir()
            else:
                dest.rename(tmp_path / "original")
                if race == "replacement":
                    dest.mkdir()
                else:
                    dest.symlink_to(tmp_path / "original", target_is_directory=True)

    client.event_hooks["request"].append(change)
    with pytest.raises(RuntimeError, match="destination"):
        clone_remote(URL, dest, s3_client=client)
    assert touched
    assert not (dest / ".talos").exists()
    if race == "sentinel":
        assert (dest / "user").read_text() == "kept"
    else:
        assert dest.is_symlink() == (race == "symlink")
        assert list(dest.iterdir()) == []


def test_legacy_and_batch_exact_transfers(tmp_path, monkeypatch):
    client, _, calls = _client(tmp_path, monkeypatch)
    source, first = _source(tmp_path / "src")
    source.branch_create("design/a")
    (source.root / "b").write_text("second")
    source.add(["b"])
    source.commit("another")
    for branch in ("main", "design/a"):
        push_remote(source, s3_client=client, branch=branch)
    outputs = []
    for mode in ("legacy", "auto"):
        monkeypatch.setenv("TALOS_TRANSFER_MODE", mode)
        dest = tmp_path / mode
        dest.mkdir()
        calls.clear()
        repo, clone = clone_remote(URL, dest, s3_client=client)
        assert repo.get_ref("refs/remotes/origin/design/a") == first
        assert (dest / "b").read_text() == "second"
        if mode == "auto":
            assert calls.count(("GET", "/v1/repos/wing")) == 1
            assert all(not path.endswith("/refs") for _, path in calls)
        calls.clear()
        fetch = fetch_remote(repo, "origin", tags=True, s3_client=client)
        outputs.append((clone, fetch))
        if mode == "auto":
            assert calls == [("GET", "/v1/repos/wing")]
        assert TalosRepository.open(dest).audit_verify()["valid"]
    assert outputs[0] == outputs[1]


def test_interrupted_clone_leaves_only_the_original_destination(tmp_path, monkeypatch):
    client, _, calls = _client(tmp_path, monkeypatch)
    source, target = _source(tmp_path / "src")
    push_remote(source, s3_client=client)
    dest = tmp_path / "new"
    dest.mkdir()
    previous = dest.stat()
    before = set(tmp_path.iterdir())
    calls.clear()

    def stop(response):
        if response.request.url.path.endswith("/transfer/read"):
            raise httpx.ReadError("interrupted")

    client.event_hooks["response"].append(stop)
    with pytest.raises(RuntimeError):
        clone_remote(URL, dest, s3_client=client)
    assert dest.stat().st_ino == previous.st_ino
    assert not list(dest.iterdir())
    assert set(tmp_path.iterdir()) == before
    assert all("/objects/" not in path for _, path in calls)
    client.event_hooks["response"].remove(stop)
    result, report = clone_remote(URL, dest, s3_client=client)
    assert result.current_branch() == "main"
    assert result.get_ref("refs/heads/main") == report["snapshot_id"] == target


def test_fetch_captures_tracking_before_discovery_for_each_alias(tmp_path, monkeypatch):
    client, _, calls = _client(tmp_path, monkeypatch)
    source, first = _source(tmp_path / "src")
    push_remote(source, s3_client=client)
    dest, _ = clone_remote(URL, tmp_path / "clone", s3_client=client)
    dest.remote_add("second", URL)
    (source.root / "b").write_text("second")
    source.add(["b"])
    tip = source.commit("next")
    push_remote(source, s3_client=client)
    calls.clear()

    def race(request):
        if request.url.path.endswith("/wing") and len(calls) == 1:
            assert dest.record_remote_ref("second", "main", None, first)

    client.event_hooks["request"].append(race)
    with pytest.raises(RuntimeError, match="changed during fetch"):
        fetch_remote(dest, "second", branch="main", s3_client=client)
    assert dest.get_ref("refs/remotes/second/main") == first
    client.event_hooks["request"].remove(race)
    calls.clear()
    fetched = fetch_remote(dest, all_remotes=True, s3_client=client)
    assert {r["remote"] for r in fetched["reports"]} == {"origin", "second"}
    assert calls.count(("GET", "/v1/repos/wing")) == 2
    for remote in ("second", "origin"):
        assert dest.get_ref(f"refs/remotes/{remote}/main") == tip
    assert dest.get_ref("refs/heads/main") == first
    assert not (dest.root / "b").exists()


def test_discovery_keeps_tracking_on_invalid_list(tmp_path, monkeypatch):
    from talos_ci.remote.http import HttpRemoteBackend

    client, _, _ = _client(tmp_path, monkeypatch)
    source, tip = _source(tmp_path / "src")
    push_remote(source, s3_client=client)
    dest, _ = clone_remote(URL, tmp_path / "clone", s3_client=client)
    discovery = HttpRemoteBackend.repo_info

    def duplicate(self):
        info = discovery(self)
        return {**info, "branches": info["branches"] * 2}

    monkeypatch.setattr(HttpRemoteBackend, "repo_info", duplicate)
    with pytest.raises(ValueError, match="Duplicate"):
        fetch_remote(dest, prune=True, s3_client=client)
    assert dest.get_ref("refs/remotes/origin/main") == tip


@pytest.mark.parametrize("swapped", ["wrapper", "result"])
def test_clone_cancellation_preserves_a_replaced_temporary_directory(tmp_path, swapped):
    from talos_ci._native import NativeRepo

    pending, result = NativeRepo._prepare_clone(tmp_path / "clone")
    result = Path(result)
    replaced = result if swapped == "result" else result.parent
    replaced.rename(tmp_path / "moved")
    replaced.mkdir()
    (replaced / "user").write_text("preserve")
    pending.cancel()
    assert (replaced / "user").read_text() == "preserve"
    assert not (tmp_path / "clone").exists()


def test_fetch_rejects_remote_reconfiguration_during_discovery(tmp_path, monkeypatch):
    client, _, calls = _client(tmp_path, monkeypatch)
    source, _ = _source(tmp_path / "src")
    push_remote(source, s3_client=client)
    repo = TalosRepository.init(tmp_path / "dest")
    repo.remote_add("origin", URL)
    calls.clear()

    def change(request):
        if request.url.path.endswith("/wing"):
            TalosRepository.open(repo.root).remote_add("origin", URL + "-other")

    client.event_hooks["request"].append(change)
    with pytest.raises(RuntimeError, match="remote changed"):
        fetch_remote(repo, "origin", s3_client=client)
    assert not repo.remote_tracking_refs("origin")
    assert calls == [("GET", "/v1/repos/wing")]


def test_pull_noncurrent_branch_preserves_the_checkout(tmp_path, monkeypatch):
    client, _, _ = _client(tmp_path, monkeypatch)
    source, initial = _source(tmp_path / "src")
    push_remote(source, s3_client=client)
    local, _ = clone_remote(URL, tmp_path / "dest", s3_client=client)
    local.branch_create("scratch")
    local.checkout("scratch")
    (source.root / "a").write_text("remote\n")
    source.add(["a"])
    target = source.commit("new tip")
    push_remote(source, s3_client=client)
    report = pull_remote(local, branch="main", s3_client=client)
    assert report["status"] == "fast_forward"
    assert local.current_branch() == "scratch"
    assert local.resolve_rev("HEAD") == initial
    assert local.get_ref("refs/heads/main") == local.get_ref("refs/remotes/origin/main") == target
    assert (local.root / "a").read_text() == "origin\n"


def test_forced_pull_cannot_clear_a_pending_merge(tmp_path, monkeypatch):
    client, _, _ = _client(tmp_path, monkeypatch)
    source, _ = _source(tmp_path / "src")
    push_remote(source, s3_client=client)
    source.branch_create("side")
    (source.root / "a").write_text("main\n")
    source.add(["a"])
    initial = source.commit("main")
    push_remote(source, s3_client=client)
    source.checkout("side")
    (source.root / "a").write_text("side\n")
    source.add(["a"])
    source.commit("side")
    push_remote(source, s3_client=client)
    local, _ = clone_remote(URL, tmp_path / "dest", s3_client=client)
    assert local.merge("refs/remotes/origin/side")["status"] == "conflict"
    before = local.status()
    contents = (local.root / "a").read_bytes()
    source.checkout("main")
    (source.root / "a").write_text("new remote\n")
    source.add(["a"])
    target = source.commit("new remote")
    push_remote(source, s3_client=client)
    with pytest.raises(RuntimeError, match="pending"):
        pull_remote(local, force=True, s3_client=client)
    assert local.get_ref("refs/remotes/origin/main") == target
    assert local.get_ref("refs/heads/main") == initial
    assert local.status()["conflicts"] == before["conflicts"] != []
    assert local.status()["staged"] == before["staged"]
    assert (local.root / "a").read_bytes() == contents


def test_empty_discovery_cannot_prune_after_remote_reconfiguration(tmp_path, monkeypatch):
    client, _, calls = _client(tmp_path, monkeypatch)
    repo, tip = _source(tmp_path / "src")
    assert repo.record_remote_ref("origin", "old", None, tip)

    def change(request):
        if request.url.path.endswith("/wing"):
            TalosRepository.open(repo.root).remote_add("origin", URL + "-other")

    client.event_hooks["request"].append(change)
    with pytest.raises(RuntimeError, match="changed before prune"):
        fetch_remote(repo, "origin", prune=True, s3_client=client)
    assert repo.remote_tracking_refs("origin") == {"old": tip}
    assert calls == [("GET", "/v1/repos/wing")]
