import json
import shutil
import socket
import ssl
import subprocess
import threading
from contextlib import contextmanager
from pathlib import Path

import httpx
import pytest
import uvicorn
from fastapi.testclient import TestClient
from talos_ci import TalosRepository
from talos_ci.remote.frames import Record
from talos_ci.remote.http import HttpRemoteBackend
from talos_ci.remote.negotiation import PROBE, READ, WRITE, Key, Outcome
from talos_ci.server import ServerSettings, create_app

FIXTURES = Path(__file__).parents[1] / "fixtures" / "transfer_v1"


def hosted(root, capabilities=None):
    options = {} if capabilities is None else {"transfer_capabilities": capabilities}
    app = create_app(ServerSettings(data_dir=root, accounts_enabled=True, **options))
    app.state.accounts.add_user("owner", "temporary password", admin=True)
    token = app.state.accounts.issue_token("owner", "transfer")["token"]
    repo = TalosRepository.init(root / "repos" / "wing")
    return app, token, repo


def test_default_capabilities_and_environment_overrides(tmp_path, monkeypatch):
    from talos_ci.server.transfer_api import capabilities

    monkeypatch.delenv("TALOS_TRANSFER_CAPABILITIES", raising=False)
    settings = ServerSettings(data_dir=tmp_path, accounts_enabled=True)
    assert capabilities(settings) == [PROBE, READ, WRITE]
    assert not capabilities(ServerSettings())
    assert not capabilities(ServerSettings(data_dir=tmp_path))
    monkeypatch.setenv("TALOS_TRANSFER_CAPABILITIES", "")
    assert not capabilities(ServerSettings(data_dir=tmp_path, accounts_enabled=True))
    assert capabilities(settings) == [PROBE, READ, WRITE]
    monkeypatch.setenv("TALOS_TRANSFER_CAPABILITIES", f" {PROBE}, subset-v1, {READ}, {PROBE} ")
    settings = ServerSettings(data_dir=tmp_path, accounts_enabled=True)
    assert capabilities(settings) == [PROBE, READ, "subset-v1"]
    for partial in [(PROBE,), (READ,), (WRITE,), ()]:
        config = ServerSettings(
            data_dir=tmp_path, accounts_enabled=True, transfer_capabilities=(*partial, "subset-v1")
        )
        assert capabilities(config) == list(partial)
    assert not capabilities(ServerSettings(data_dir=tmp_path))


def test_discovery_uses_head_without_scanning_the_workspace(tmp_path, monkeypatch):
    app, token, repo = hosted(tmp_path, ())
    client = TestClient(app, headers={"Authorization": f"Bearer {token}"})

    def forbidden(*args):
        pytest.fail("discovery walked the worktree")

    monkeypatch.setattr(TalosRepository, "status", forbidden)

    def default():
        response = client.get("/v1/repos/wing")
        assert response.status_code == 200
        metadata = response.json()
        assert metadata["capabilities"] == ["force-with-lease-v1", "tags-v1"]
        assert "batch_v1" not in metadata
        return metadata["default_branch"]

    assert default() == "main"
    (repo.root / "data").write_text("first")
    repo.add(["data"])
    tip = repo.commit("first")
    repo.branch_create("a")
    repo.checkout("a")
    assert default() == "main"
    repo.checkout("main")
    repo.branch_rename("main", "wing")
    assert default() == "wing"
    repo.checkout(tip)
    assert repo.current_branch() is None
    assert default() == "a"


@contextmanager
def serve_tls(root, app):
    if not shutil.which("openssl"):
        pytest.skip("TLS integration requires the openssl command")
    key, cert = root / "key.pem", root / "cert.pem"
    subprocess.run(
        [
            "openssl",
            "req",
            "-x509",
            "-newkey",
            "rsa:2048",
            "-nodes",
            "-days",
            "1",
            "-subj",
            "/CN=localhost",
            "-addext",
            "subjectAltName=IP:127.0.0.1",
            "-keyout",
            str(key),
            "-out",
            str(cert),
        ],
        check=True,
        capture_output=True,
    )
    ready = threading.Event()

    class Server(uvicorn.Server):
        async def startup(self, sockets=None):
            await super().startup(sockets)
            ready.set()

    with socket.socket() as listener:
        listener.bind(("127.0.0.1", 0))
        port = listener.getsockname()[1]
        config = uvicorn.Config(
            app,
            host="127.0.0.1",
            port=port,
            ssl_certfile=str(cert),
            ssl_keyfile=str(key),
            log_level="error",
            lifespan="off",
            ws="none",
            http="h11",
            timeout_graceful_shutdown=2,
        )
        server = Server(config)
        thread = threading.Thread(target=server.run, kwargs={"sockets": [listener]}, daemon=True)
        thread.start()
        try:
            assert ready.wait(10) and server.started
            yield f"https://127.0.0.1:{port}/wing", ssl.create_default_context(cafile=cert)
        finally:
            server.should_exit = True
            thread.join(10)
            assert not thread.is_alive()


def records():
    manifest = json.loads((FIXTURES / "manifest.json").read_bytes())
    for name in ("encoded_chunk", "other_chunk", "selected_layout", "artifact"):
        item = manifest["inputs"][name]
        yield Record(Key(item["kind"], item["key"]), bytes.fromhex(item["payload_hex"]))


def test_tls_batch_and_legacy_client_share_storage_and_connection(tmp_path):
    app, token, repo = hosted(tmp_path, (PROBE, READ, WRITE))
    connections = set()
    calls = []

    async def monitor(scope, receive, send):
        connections.add(scope["client"])
        calls.append((scope["method"], scope["path"]))
        await app(scope, receive, send)

    with (
        serve_tls(tmp_path, monitor) as (url, context),
        httpx.Client(
            verify=context, trust_env=False, limits=httpx.Limits(max_connections=1)
        ) as client,
    ):
        backend = HttpRemoteBackend(url, client=client, token=token)
        batch = backend.batch(required=True)
        inputs = list(records())
        keys = [record.key for record in inputs]
        assert batch.probe(keys) == [False] * 4
        for page in (inputs[:2], inputs[2:3], inputs[3:]):
            assert list(batch.write_page(page)) == [Outcome.STORED] * len(page)
            assert list(batch.write_page(page)) == [Outcome.IDENTICAL] * len(page)
        assert batch.probe(keys) == [True] * 4
        assert [r for page in batch.read_pages(keys) for r in page.records] == inputs
        batch.close()
        for item in inputs:
            assert backend.get(item.key.backend_key) == item.payload
        backend.close()
        assert not client.is_closed
        assert len(connections) == 1
        assert calls.count(("POST", "/v1/repos/wing/transfer/read")) == 1
        assert calls.count(("POST", "/v1/repos/wing/transfer/write")) == 6
        assert not repo.branches()
        assert not repo.tag_list()


@pytest.mark.parametrize("buffer", [True, False])
def test_tls_proxy_discarded_responses_and_explicit_reconciliation(tmp_path, buffer):
    from starlette.requests import Request
    from starlette.responses import Response

    app, token, repo = hosted(tmp_path, (PROBE, READ, WRITE))
    events = []
    inputs = list(records())[:2]
    keys = [item.key for item in inputs]
    phase = "setup"

    async def proxy(scope, receive, send):
        request = Request(scope, receive)
        path = request.url.path
        endpoint = path.rsplit("/", 1)[-1]
        events.append(endpoint)
        if phase == "limited" and endpoint == "write":
            await Response(status_code=413)(scope, receive, send)
            return
        if phase == "busy" and events.count("probe") == 1:
            await Response(status_code=429, headers={"Retry-After": "0"})(scope, receive, send)
            return
        body = await request.body() if buffer else request.stream()
        headers = {
            k: v
            for k, v in request.headers.items()
            if k in ("content-type", "authorization", "accept-encoding")
        }
        async with (
            httpx.AsyncClient(verify=verify, trust_env=False) as upstream,
            upstream.stream(
                request.method, origin + path, headers=headers, content=body
            ) as response,
        ):
            data = await response.aread() if buffer else None
            cut = phase == "lost" and endpoint == "write"
            cut |= phase == "retry" and endpoint == "read" and events.count("read") == 1
            raw = [(b"content-type", response.headers["content-type"].encode())]
            if cut:
                raw.append((b"content-length", b"4096"))
            await send(
                {"type": "http.response.start", "status": response.status_code, "headers": raw}
            )
            if cut:
                await send({"type": "http.response.body", "body": b"x", "more_body": True})
                return
            if data is None:
                async for part in response.aiter_raw():
                    await send({"type": "http.response.body", "body": part, "more_body": True})
            await send({"type": "http.response.body", "body": data or b""})

    front = tmp_path / "front"
    front.mkdir()
    with serve_tls(tmp_path, app) as (remote, verify), serve_tls(front, proxy) as (url, context):
        origin = remote.removesuffix("/wing")
        with httpx.Client(verify=context, trust_env=False) as client:
            backend = HttpRemoteBackend(url, client=client, token=token)
            batch = backend.batch(required=True)
            phase = "busy"
            assert batch.probe(keys) == [False, False]
            assert events.count("probe") == 2
            phase = "limited"
            with pytest.raises((ValueError, RuntimeError)):
                batch.write_page(inputs)
            assert events.count("write") == 1
            assert not repo.has_raw_blob("chunk", keys[0].hex)
            phase = "lost"
            with pytest.raises((ValueError, RuntimeError)):
                batch.write_page(inputs)
            assert events.count("write") == 2
            assert repo.has_raw_blob("chunk", keys[1].hex)
            phase = "reconcile"
            assert batch.probe(keys) == [True, True]
            assert list(batch.write_page(inputs)) == [Outcome.IDENTICAL] * 2
            phase = "retry"
            assert [r for p in batch.read_pages(keys) for r in p.records] == inputs
            assert events.count("read") == 2
            assert not repo.branches()
            batch.close()


def test_tls_permission_revocation_between_pages(tmp_path, caplog):
    import logging

    from talos_ci.remote.batch_http import BatchHttpError, open_batch
    from talos_ci.remote.negotiation import Limits

    app, _, repo = hosted(tmp_path, (READ,))
    accounts = app.state.accounts
    accounts.add_user("reader", "temporary password")
    token = accounts.issue_token("reader", "transfer")["token"]
    with accounts.connect() as db:
        db.execute("INSERT INTO repo_members VALUES ('wing', 'reader', 'read')")
    entries = list(records())[:2]
    for record in entries:
        repo.import_raw_blob(record.key.kind, record.key.hex, record.payload)
    caplog.set_level(logging.DEBUG, logger="talos_ci.server.transfer_api")
    with (
        serve_tls(tmp_path, app) as (url, context),
        httpx.Client(verify=context, trust_env=False) as client,
    ):
        backend = HttpRemoteBackend(url, client=client, token=token)
        batch = open_batch(backend, limits=Limits(max_records=1), required=True)
        pages = batch.read_pages([entry.key for entry in entries])
        assert next(pages).records[0] == entries[0]
        with accounts.connect() as db:
            db.execute("DELETE FROM repo_members WHERE username='reader'")
        with pytest.raises(BatchHttpError) as error:
            next(pages)
        assert error.value.status_code in (403, 404)
        assert batch.bytes_in_flight == 0
        batch.close()
    assert all(
        f"{phase}=" in caplog.text for phase in ("authenticate", "open", "store", "transmit")
    )
    assert token not in caplog.text


def test_native_storage_failure_while_reading_preserves_reference(
    tmp_path, monkeypatch, storage_failure, caplog
):
    from talos_ci.remote.negotiation import encode_read_request
    from talos_ci.server import transfer_store
    from test_storage_durability import _assert_sanitized

    def fail(*args):
        raise storage_failure

    app, token, repo = hosted(tmp_path, (READ,))
    item = next(iter(records()))
    repo.import_raw_blob(item.key.kind, item.key.hex, item.payload)
    monkeypatch.setattr(transfer_store, "export_verified", fail)
    with TestClient(app) as client:
        response = client.post(
            "/v1/repos/wing/transfer/read",
            headers={"Authorization": f"Bearer {token}", "Content-Type": "application/json"},
            content=encode_read_request([item.key]),
        )
    _assert_sanitized(response, caplog, tmp_path)
