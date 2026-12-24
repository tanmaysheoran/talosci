import os
import socket
import time
from contextlib import contextmanager
from functools import partial
from pathlib import Path
from threading import Thread
from types import SimpleNamespace

import anyio
import httpx
import pytest
import uvicorn
from fastapi.testclient import TestClient
from talos_ci import TalosRepository, blake3_hex
from talos_ci.remote.frames import MEDIA_TYPE, Operation, PageReader, Record, encode_page
from talos_ci.remote.negotiation import (
    PROBE,
    PROTOCOL_LIMITS,
    READ,
    WRITE,
    CapacityError,
    Key,
    encode_probe_request,
    encode_read_request,
    parse_outcomes,
    parse_probe,
)
from talos_ci.server import (
    ServerSettings,
    create_app,
    transfer_api,
    transfer_limits,
    transfer_store,
)
from talos_ci.server.transfer_limits import TransferGate
from test_hosted_mesh_merge import WRITE as WRITE_HEADER
from test_hosted_mesh_merge import _grant_role, _login
from test_storage_durability import _alternate_layouts, _assert_sanitized, _fail_confirmation, _seed

ALL = (PROBE, READ, WRITE)
BASE = "/v1/repos/wing"
JSON = {"Content-Type": "application/json"}
FRAMED = {"Content-Type": MEDIA_TYPE}
ABSENT = "ab" * 32


@pytest.fixture(autouse=True)
def gate(monkeypatch):
    fresh = TransferGate(wait_seconds=0.05)
    monkeypatch.setattr(transfer_limits, "gate", fresh)
    yield fresh
    assert fresh.usage == (0, 0, 0)


def _client(app, username=None):
    client = TestClient(app, base_url="https://talos.test", raise_server_exceptions=False)
    if username is not None:
        token = app.state.accounts.issue_token(username, "batch")["token"]
        client.headers["Authorization"] = f"Bearer {token}"
    return client


def _hosted(tmp_path, capabilities=ALL, **settings):
    app = create_app(
        ServerSettings(
            data_dir=tmp_path / "data", accounts_enabled=True, transfer_capabilities=capabilities, **settings
        )
    )
    app.state.accounts.add_user("maintainer", "a safe password", admin=True)
    repo = TalosRepository.init(tmp_path / "data/repos/wing")
    return app, _client(app, "maintainer"), repo


def _records(repo, revision, kind):
    hashes = repo.collect_sync_inventory(revision)[kind + "s"]
    return [Record(Key(kind, item), repo.export_raw_blob(kind, item)) for item in hashes]


def _chunk(data):
    return Record(Key("chunk", blake3_hex(data)), b"\0" + data)


def _chunk_path(repo, key):
    return repo.root / ".talos/store/chunks" / key.hex[:2] / key.hex[2:4] / f"{key.hex}.chk"


def _import(repo, *records):
    for record in records:
        repo.import_raw_blob(record.key.kind, record.key.hex, record.payload)


def _write(client, records, repo="wing"):
    body = b"".join(encode_page(Operation.WRITE, records))
    return client.post(f"/v1/repos/{repo}/transfer/write", content=body, headers=FRAMED)


def _probe(client, keys, repo="wing"):
    body = encode_probe_request(keys)
    return client.post(f"/v1/repos/{repo}/transfer/probe", content=body, headers=JSON)


def _read(client, keys):
    return client.post(f"{BASE}/transfer/read", content=encode_read_request(keys), headers=JSON)


def _page(response, keys):
    assert response.status_code == 200, response.text
    assert response.headers["content-type"] == MEDIA_TYPE
    assert int(response.headers["content-length"]) == len(response.content)
    with PageReader(Operation.READ, expected=keys) as reader:
        reader.feed(response.content)
        return reader.finish()


def _present(response, keys):
    assert response.status_code == 200, response.text
    return parse_probe(response.content, keys)


def _outcomes(response, records):
    assert response.status_code == 200, response.text
    return parse_outcomes(response.content, [record.key for record in records])


def _refused(response, status, code, index=None):
    expected = {"code": code} if index is None else {"code": code, "index": index}
    assert (response.status_code, response.json()["detail"]) == (status, expected)


def _storage_failed(response, caplog, tmp_path):
    assert response.status_code == 500
    assert str(tmp_path) not in response.text
    detail = response.json()["detail"]
    assert set(detail) == {"code", "message"} and detail["code"] == "storage_failed"
    reference = detail["message"].rsplit(" ", 1)[1]
    assert any(reference in record.getMessage() for record in caplog.records)


def test_capabilities_need_hosting_configuration_and_native_support(tmp_path, monkeypatch):
    hosted = partial(ServerSettings, data_dir=tmp_path, accounts_enabled=True)
    assert transfer_api.capabilities(hosted(transfer_capabilities=())) == []
    assert transfer_api.capabilities(hosted(transfer_capabilities=(WRITE, READ, PROBE))) == [*ALL]
    assert transfer_api.capabilities(hosted(transfer_capabilities=(READ,))) == [READ]
    assert transfer_api.capabilities(ServerSettings(transfer_capabilities=ALL)) == []
    standalone = ServerSettings(data_dir=tmp_path, transfer_capabilities=ALL)
    assert transfer_api.capabilities(standalone) == []
    monkeypatch.setattr(transfer_api, "NativeRepo", SimpleNamespace(_stored_lengths=len))
    assert transfer_api.capabilities(hosted(transfer_capabilities=ALL)) == [PROBE]


def test_each_route_enforces_its_own_capability(tmp_path):
    _, client, _ = _hosted(tmp_path, (PROBE,))
    record = _chunk(b"disabled")
    assert _present(_probe(client, [record.key]), [record.key]) == (False,)
    _refused(_read(client, [record.key]), 404, "capability_disabled")
    _refused(_write(client, [record]), 404, "capability_disabled")


def test_batches_publish_a_readable_history_and_match_single_routes(tmp_path):
    _, client, repo = _hosted(tmp_path)
    source, tip = _seed(tmp_path / "source")
    pages = [_records(source, tip, kind) for kind in ("chunk", "layout", "object")]
    records = [record for page in pages for record in page]
    keys = [record.key for record in reversed(records)]
    assert _present(_probe(client, keys), keys) == (False,) * len(keys)
    for page in pages:
        assert set(_outcomes(_write(client, page), page)) == {"stored"}
        assert set(_outcomes(_write(client, page), page)) == {"identical"}
    assert client.get(BASE).json()["branches"] == []
    assert _present(_probe(client, keys), keys) == (True,) * len(keys)
    page = _page(_read(client, keys), keys)
    assert not page.more
    assert page.records == tuple(reversed(records))
    for record in records:
        single = client.get(f"{BASE}/{record.key.kind}s/{record.key.hex}")
        assert single.content == record.payload
    update = {"branch": "main", "expected_old": None, "new": tip}
    assert client.put(f"{BASE}/refs", json=update).status_code == 200
    assert repo.read_snapshot_file("main", "a.txt") == b"one\n"


def test_probe_keeps_kind_position_and_repository_scope(tmp_path):
    _, client, repo = _hosted(tmp_path)
    TalosRepository.init(tmp_path / "data/repos/other")
    record = _chunk(b"private")
    _import(repo, record)
    keys = [Key("object", record.key.hex), record.key, Key("chunk", ABSENT)]
    assert _present(_probe(client, keys), keys) == (False, True, False)
    assert _present(_probe(client, keys, "other"), keys) == (False,) * 3
    many = [Key("chunk", f"{value:064x}") for value in range(2047)] + [record.key]
    assert _present(_probe(client, many), many) == (False,) * 2047 + (True,)


def test_access_policy_applies_to_every_endpoint(tmp_path):
    app, _, repo = _hosted(tmp_path)
    accounts = app.state.accounts
    for name in ("outsider", "reader", "writer"):
        accounts.add_user(name, f"{name} password")
    _grant_role(app, "reader", "wing", "read")
    _grant_role(app, "writer", "wing", "write")
    record = _chunk(b"access")

    def statuses(client):
        return [
            _probe(client, [record.key]).status_code,
            _read(client, [record.key]).status_code,
            _write(client, [record]).status_code,
        ]

    assert statuses(_client(app)) == [401, 401, 401]
    assert statuses(_client(app, "outsider")) == [403, 403, 403]
    assert statuses(_client(app, "reader")) == [200, 404, 403]
    assert not repo.has_raw_blob("chunk", record.key.hex)
    assert _write(_client(app, "writer"), [record]).status_code == 200
    assert _probe(_client(app, "maintainer"), [record.key], "unknown").status_code == 404
    session = _client(app)
    _login(session, "writer", "writer password")
    assert statuses(session) == [403, 403, 403]
    session.headers.update(WRITE_HEADER)
    assert statuses(session) == [200, 200, 200]
    session.headers["Origin"] = "https://elsewhere.test"
    assert statuses(session) == [403, 403, 403]


def test_role_revoked_during_an_upload_prevents_installation(tmp_path, monkeypatch):
    app, _, repo = _hosted(tmp_path)
    app.state.accounts.add_user("writer", "writer password")
    _grant_role(app, "writer", "wing", "write")
    client = _client(app, "writer")
    check = transfer_api.require_repo_role
    calls = []

    def revoke_after_first(*args):
        calls.append(args)
        if len(calls) == 2:
            _grant_role(app, "writer", "wing", "read")
        return check(*args)

    monkeypatch.setattr(transfer_api, "require_repo_role", revoke_after_first)
    record = _chunk(b"revoked")
    assert _write(client, [record]).status_code == 403
    assert not repo.has_raw_blob("chunk", record.key.hex)


def _keys_body(rows, version="1"):
    listed = ",".join(f'["{kind}","{value}"]' for kind, value in rows)
    return f'{{"version":{version},"keys":[{listed}]}}'.encode()


@pytest.mark.parametrize("endpoint", ["probe", "read"])
@pytest.mark.parametrize(
    ("body", "status", "code", "index"),
    [
        (b"", 422, "invalid_json", None),
        (_keys_body([("chunk", ABSENT)], "true"), 422, "unsupported_version", None),
        (b'{"version":1,"version":1,"keys":[]}', 422, "duplicate_name", None),
        (_keys_body([]), 422, "empty_items", None),
        (_keys_body([("chunk", ABSENT)] * 2), 422, "duplicate_key", 1),
        (_keys_body([("chunk", ABSENT), ("chunks", ABSENT)]), 422, "invalid_key", 1),
        (b" " * (PROTOCOL_LIMITS.max_control_bytes + 1), 413, "control_too_large", None),
    ],
)
def test_malformed_control_bodies(tmp_path, endpoint, body, status, code, index):
    _, client, _ = _hosted(tmp_path)
    url = f"{BASE}/transfer/{endpoint}"
    _refused(client.post(url, content=body, headers=JSON), status, code, index)
    _refused(client.post(url, content=iter([body]), headers=JSON), status, code, index)


def test_item_ceilings_and_media_types(tmp_path):
    _, client, _ = _hosted(tmp_path)
    rows = [("chunk", f"{value:064x}") for value in range(2049)]
    for endpoint, count in [("probe", 2049), ("read", 513)]:
        url = f"{BASE}/transfer/{endpoint}"
        response = client.post(url, content=_keys_body(rows[:count]), headers=JSON)
        _refused(response, 413, "too_many_items")
    for endpoint, headers in [("probe", JSON), ("read", JSON), ("write", FRAMED)]:
        url = f"{BASE}/transfer/{endpoint}"
        wrong = client.post(url, content=b"{}", headers={"Content-Type": "text/plain"})
        _refused(wrong, 415, "unsupported_media_type")
        packed = client.post(url, content=b"{}", headers={**headers, "Content-Encoding": "gzip"})
        _refused(packed, 415, "unsupported_encoding")


@pytest.mark.parametrize(
    ("offset", "patch", "status", "code", "index"),
    [
        (0, b"TCB2", 422, "unsupported_version", None),
        (4, b"\1", 422, "invalid_operation", None),
        (5, b"\1", 422, "invalid_flags", None),
        (6, b"\2\1", 413, "too_many_records", None),
        (8, b"\x7f", 413, "body_too_large", None),
        (16, b"\1", 422, "mixed_kinds", 1),
    ],
)
def test_malformed_pages_install_nothing(tmp_path, offset, patch, status, code, index):
    _, client, repo = _hosted(tmp_path)
    records = [_chunk(b"one"), _chunk(b"two")]
    wire = b"".join(encode_page(Operation.WRITE, records))
    url = f"{BASE}/transfer/write"
    damaged = wire[:offset] + patch + wire[offset + len(patch) :]
    _refused(client.post(url, content=damaged, headers=FRAMED), status, code, index)
    _refused(client.post(url, content=wire[:-1], headers=FRAMED), 422, "truncated", 1)
    _refused(client.post(url, content=wire + b"\0", headers=FRAMED), 422, "trailing_data")
    oversized = {**FRAMED, "Content-Length": str(PROTOCOL_LIMITS.max_body_bytes + 1)}
    _refused(client.post(url, content=wire, headers=oversized), 413, "body_too_large")
    assert not any(repo.has_raw_blob("chunk", record.key.hex) for record in records)


@pytest.mark.parametrize("failing", [0, 1, 2])
def test_invalid_member_fails_the_page_and_keeps_a_reconcilable_prefix(tmp_path, failing):
    _, client, repo = _hosted(tmp_path)
    records = [_chunk(data) for data in (b"first", b"second", b"third")]
    damaged = list(records)
    damaged[failing] = Record(records[failing].key, b"\0damaged")
    _refused(_write(client, damaged), 422, "invalid_blob", failing)
    held = [repo.has_raw_blob("chunk", record.key.hex) for record in records]
    assert held == [position < failing for position in range(3)]
    outcomes = _outcomes(_write(client, records), records)
    assert [outcome == "identical" for outcome in outcomes] == held


@pytest.mark.parametrize("racing", [False, True])
def test_layout_conflicts_keep_the_selected_layout(tmp_path, monkeypatch, racing):
    _, client, repo = _hosted(tmp_path)
    plain, meshed, (plain_tip, meshed_tip), content, _ = _alternate_layouts(tmp_path)
    other, tip = _seed(tmp_path / "source", {"a.txt": b"one\n"})
    winner, = _records(plain, plain_tip, "layout")
    loser, = _records(meshed, meshed_tip, "layout")
    _import(repo, *_records(plain, plain_tip, "chunk"), winner)
    if racing:
        monkeypatch.setattr(TalosRepository, "has_raw_blob", lambda *_: False)
    page = [*_records(other, tip, "layout"), loser]
    _refused(_write(client, page), 409, "immutable_conflict", 1)
    assert repo.export_raw_blob("layout", content) == winner.payload


def test_chunk_encoding_conflicts_are_strict(tmp_path):
    _, client, repo = _hosted(tmp_path)
    data = b"compressible " * 200
    source, tip = _seed(tmp_path / "source", {"a.txt": data})
    stored, = _records(source, tip, "chunk")
    raw = _chunk(data)
    assert raw.key == stored.key and raw.payload != stored.payload
    _import(repo, stored)
    _refused(_write(client, [_chunk(b"before"), raw]), 409, "immutable_conflict", 1)
    assert repo.export_raw_blob("chunk", raw.key.hex) == stored.payload


@pytest.mark.parametrize("confirmed", [0, 1, 2])
def test_reused_keys_need_confirmation_before_success(
    tmp_path, monkeypatch, caplog, storage_failure, confirmed
):
    _, client, repo = _hosted(tmp_path, group_install=False)
    records = [_chunk(data) for data in (b"first", b"second", b"third")]
    _import(repo, *records)
    with monkeypatch.context() as patch:
        calls = _fail_confirmation(patch, storage_failure, "chunk", after=confirmed)
        _assert_sanitized(_write(client, records), caplog, tmp_path)
        assert calls == [("chunk", [record.key.hex]) for record in records[: confirmed + 1]]
    assert set(_outcomes(_write(client, records), records)) == {"identical"}
    fresh = _chunk(b"fresh")
    store = repo.root / ".talos/store/chunks"
    store.chmod(0o500)
    try:
        _assert_sanitized(_write(client, [fresh]), caplog, tmp_path)
    finally:
        store.chmod(0o700)
    assert [*_outcomes(_write(client, [fresh]), [fresh])] == ["stored"]


def test_reads_continue_from_the_exact_suffix_and_report_holes(tmp_path, monkeypatch):
    _, client, repo = _hosted(tmp_path)
    records = [_chunk(bytes([value]) * 100) for value in range(5)]
    _import(repo, *records)
    small = partial(transfer_store.plan_page, target=16 + 2 * (41 + 101))
    monkeypatch.setattr(transfer_api, "plan_page", small)
    pending = [record.key for record in records]
    received, sizes = [], []
    while pending:
        page = _page(_read(client, pending), pending)
        received.extend(page.records)
        sizes.append(len(page.records))
        pending = pending[len(page.records) :]
        assert page.more == bool(pending)
    assert received == records and sizes == [2, 2, 1]
    absent = Key("chunk", ABSENT)
    _refused(_read(client, [absent, records[0].key]), 404, "missing", 0)
    _refused(_read(client, [records[0].key, absent]), 404, "missing", 1)
    keys = [record.key for record in records[:3]] + [absent]
    assert len(_page(_read(client, keys), keys).records) == 2
    oversized = [PROTOCOL_LIMITS.max_body_bytes]
    monkeypatch.setattr(transfer_store, "measure", lambda *_: oversized)
    _refused(_read(client, [absent]), 413, "single_required", 0)


@pytest.mark.parametrize("settles", [True, False])
def test_length_change_replans_a_bounded_number_of_times(tmp_path, monkeypatch, settles):
    _, client, repo = _hosted(tmp_path)
    record = _chunk(b"changing")
    _import(repo, record)
    measure = transfer_store.measure
    calls = []

    def unstable(*args):
        calls.append(args)
        stale = len(calls) == 1 if settles else len(calls) % 2 == 1
        return [length + stale for length in measure(*args)]

    monkeypatch.setattr(transfer_store, "measure", unstable)
    response = _read(client, [record.key])
    if settles:
        assert _page(response, [record.key]).records == (record,)
        assert len(calls) == 3
    else:
        _refused(response, 503, "storage_changed")
        assert len(calls) == 2 * transfer_api.READ_ATTEMPTS


def test_blob_collected_after_planning_is_missing(tmp_path, monkeypatch):
    _, client, repo = _hosted(tmp_path)
    records = [_chunk(b"kept"), _chunk(b"collected")]
    _import(repo, *records)
    export = transfer_store.export_verified

    def collect_first(repository, key, length):
        if key == records[1].key:
            _chunk_path(repo, key).unlink(missing_ok=True)
        return export(repository, key, length)

    monkeypatch.setattr(transfer_store, "export_verified", collect_first)
    _refused(_read(client, [record.key for record in records]), 404, "missing", 1)


@pytest.mark.parametrize("damage", ["corrupt", "symlink"])
def test_damaged_storage_is_not_reported_as_absence(tmp_path, caplog, damage):
    _, client, repo = _hosted(tmp_path)
    record = _chunk(b"damaged storage")
    _import(repo, record)
    path = _chunk_path(repo, record.key)
    path.unlink()
    if damage == "corrupt":
        path.write_bytes(record.payload[:-1] + b"!")
    else:
        path.symlink_to(tmp_path / "elsewhere")
        _storage_failed(_probe(client, [record.key]), caplog, tmp_path)
    _storage_failed(_read(client, [record.key]), caplog, tmp_path)


def test_busy_repository_returns_capacity_and_recovers(tmp_path, gate):
    app, client, _ = _hosted(tmp_path)
    root = app.state.projects.open("wing").root
    record = _chunk(b"busy")
    first = anyio.run(partial(gate.enter, root, writer=True))
    response = _write(client, [record])
    _refused(response, 429, "capacity")
    assert response.headers["Retry-After"] == "1"
    assert _probe(client, [record.key]).status_code == 200
    second = anyio.run(gate.enter, root)
    _refused(_probe(client, [record.key]), 429, "capacity")
    _refused(_read(client, [record.key]), 429, "capacity")
    second.close()
    second.close()
    first.close()
    assert _write(client, [record]).status_code == 200


def test_gate_drains_for_one_oversized_page_and_bounds_waiters():
    root, other = Path("wing"), Path("other")

    async def drain():
        gate = TransferGate(repository_pages=3, repository_bytes=100, service_bytes=400)
        small, large, late = [await gate.enter(root) for _ in range(3)]
        await small.reserve(60)
        async with anyio.create_task_group() as tasks:
            tasks.start_soon(large.reserve, 150)
            await anyio.sleep(0.05)
            assert not gate.try_reserve(late, 10)
            small.close()
        assert large.reserved == 150
        assert not gate.try_reserve(late, 10)
        large.close()
        assert gate.try_reserve(late, 10)
        late.close()
        assert gate.usage == (0, 0, 0)

    async def saturate():
        gate = TransferGate(service_pages=1, service_waiters=1, wait_seconds=5)
        held = await gate.enter(root)
        async with anyio.create_task_group() as tasks:
            tasks.start_soon(gate.enter, other)
            await anyio.sleep(0.05)
            with pytest.raises(CapacityError):
                await gate.enter(other)
            assert gate.usage == (1, 0, 1)
            tasks.cancel_scope.cancel()
        assert gate.usage == (1, 0, 0)
        held.close()

    anyio.run(drain)
    anyio.run(saturate)


def _eventually(condition):
    deadline = time.monotonic() + 10
    while not condition():
        assert time.monotonic() < deadline, "Condition was not reached."
        time.sleep(0.01)


@contextmanager
def _running(app):
    config = uvicorn.Config(app, host="127.0.0.1", port=0, lifespan="off", log_level="critical")
    server = uvicorn.Server(config)
    thread = Thread(target=server.run, daemon=True)
    thread.start()
    try:
        _eventually(lambda: server.started)
        yield server.servers[0].sockets[0].getsockname()[1]
    finally:
        server.should_exit = True
        thread.join(10)
        assert not thread.is_alive()


def _open_request(port, client, endpoint, media_type, length, body):
    connection = socket.socket()
    connection.setsockopt(socket.SOL_SOCKET, socket.SO_RCVBUF, 4096)
    connection.settimeout(10)
    connection.connect(("127.0.0.1", port))
    head = (
        f"POST {BASE}/transfer/{endpoint} HTTP/1.1\r\n"
        f"Host: 127.0.0.1:{port}\r\n"
        f"Authorization: {client.headers['Authorization']}\r\n"
        f"Content-Type: {media_type}\r\n"
        f"Content-Length: {length}\r\n\r\n"
    )
    connection.sendall(head.encode() + body)
    return connection


def test_real_server_streams_both_directions_without_a_request_length(tmp_path):
    app, client, _ = _hosted(tmp_path)
    records = [_chunk(os.urandom(size)) for size in (10, 300_000, 3_000_000)]
    keys = [record.key for record in records]
    headers = {"Authorization": client.headers["Authorization"]}
    with _running(app) as port, httpx.Client(headers=headers, timeout=30) as remote:
        base = f"http://127.0.0.1:{port}{BASE}/transfer"
        page = iter(encode_page(Operation.WRITE, records))
        response = remote.post(f"{base}/write", content=page, headers=FRAMED)
        assert set(_outcomes(response, records)) == {"stored"}
        body = encode_read_request(keys)
        with (
            remote.stream("POST", f"{base}/read", content=body, headers=JSON) as response,
            PageReader(Operation.READ, expected=keys) as reader,
        ):
            assert response.status_code == 200
            for part in response.iter_raw():
                reader.feed(part)
            assert reader.finish().records == tuple(records)


def test_disconnect_and_slow_uploads_release_their_slots(tmp_path, monkeypatch, gate):
    app, client, repo = _hosted(tmp_path)
    record = _chunk(b"interrupted")
    body = b"".join(encode_page(Operation.WRITE, [record]))
    with _running(app) as port:
        arguments = (port, client, "write", MEDIA_TYPE, len(body), body[:-1])
        with _open_request(*arguments):
            _eventually(lambda: gate.usage[:2] == (1, len(body)))
        _eventually(lambda: gate.usage == (0, 0, 0))
        monkeypatch.setattr(transfer_api, "IDLE_SECONDS", 0.1)
        with _open_request(*arguments) as connection:
            reply = b""
            while b"body_timeout" not in reply:
                part = connection.recv(4096)
                assert part, reply
                reply += part
            assert reply.startswith(b"HTTP/1.1 408")
    assert not repo.has_raw_blob("chunk", record.key.hex)


def test_stalled_download_releases_its_page_and_never_looks_complete(tmp_path, monkeypatch, gate):
    app, client, repo = _hosted(tmp_path)
    record = _chunk(os.urandom(15 * 1024 * 1024))
    _import(repo, record)
    monkeypatch.setattr(transfer_api, "IDLE_SECONDS", 0.5)
    body = encode_read_request([record.key])
    with _running(app) as port:
        with _open_request(port, client, "read", "application/json", len(body), body) as stalled:
            _eventually(lambda: gate.usage[1] > len(record.payload))
            _eventually(lambda: gate.usage == (0, 0, 0))
            received = 0
            try:
                while part := stalled.recv(1024 * 1024):
                    received += len(part)
            except ConnectionResetError:
                pass
        assert 0 < received < len(record.payload)
