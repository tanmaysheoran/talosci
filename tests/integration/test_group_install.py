import os
import subprocess
import sys
from threading import Thread

import pytest
from talos_ci import StorageDurabilityError, TalosRepository, blake3_hex
from talos_ci._native import NativeRepo
from talos_ci.remote.frames import Record
from talos_ci.server import transfer_store
from test_batch_server import _chunk as _record
from test_batch_server import (
    _chunk_path,
    _hosted,
    _import,
    _outcomes,
    _refused,
    _write,
)
from test_storage_durability import _assert_sanitized

MAX_KEYS = 64
MAX_BYTES = 16 * 1024 * 1024
HOLD_LOCK = """\
import fcntl
import select
import sys

with open(sys.argv[1], "a+b") as lock:
    fcntl.flock(lock, fcntl.LOCK_EX)
    print("held", flush=True)
    select.select([sys.stdin], [], [], 10)
"""


def _chunk(data):
    return blake3_hex(data), b"\0" + data


def _install(repo, records):
    return repo._native._install_chunk_page(records)


def _held(repo, records):
    return [repo.has_raw_blob("chunk", key) for key, _ in records]


@pytest.fixture
def repo(tmp_path):
    return TalosRepository.init(tmp_path / "repo")


def test_page_returns_one_outcome_per_record_in_order(repo):
    records = [_chunk(data) for data in (b"first", b"second", b"third")]
    assert _install(repo, records[1:2]) == ([True], None, False)
    assert _install(repo, records) == ([True, False, True], None, False)
    assert _install(repo, records[::-1]) == ([False] * 3, None, False)
    for key, payload in records:
        assert repo.export_raw_blob("chunk", key) == payload
    assert repo.get_ref("refs/heads/main") is None


@pytest.mark.parametrize("refused", [0, 1, 2])
def test_invalid_member_returns_its_index_and_no_outcomes(repo, refused):
    records = [_chunk(data) for data in (b"first", b"second", b"third")]
    damaged = list(records)
    damaged[refused] = (records[refused][0], b"\0damaged")
    assert _install(repo, damaged) == ([], refused, False)
    held = _held(repo, records)
    assert held == [position < refused for position in range(3)]
    assert _install(repo, records) == ([not value for value in held], None, False)


def test_another_valid_encoding_is_a_conflict(tmp_path, repo):
    data = b"compressible " * 200
    source = TalosRepository.init(tmp_path / "source")
    (source.root / "a.txt").write_bytes(data)
    source.add(["a.txt"])
    key, = source.collect_sync_inventory(source.commit("source"))["chunks"]
    packed = source.export_raw_blob("chunk", key)
    raw = _chunk(data)
    assert raw[0] == key and raw[1] != packed
    assert _install(repo, [(key, packed)]) == ([True], None, False)
    assert _install(repo, [_chunk(b"before"), raw, _chunk(b"after")]) == ([], 1, True)
    assert repo.export_raw_blob("chunk", key) == packed
    assert _held(repo, [_chunk(b"before"), _chunk(b"after")]) == [True, False]


def test_binding_refuses_malformed_pages_before_installing(repo):
    small = [_chunk(value.to_bytes(4, "big")) for value in range(MAX_KEYS + 1)]
    key, payload = small[0]
    for records, error, match in [
        ([], RuntimeError, "between 1 and 64"),
        (small, RuntimeError, "between 1 and 64"),
        ([small[0], small[1], small[0]], RuntimeError, "duplicate chunk"),
        ([small[0], _chunk(bytes(MAX_BYTES - 1))], RuntimeError, "chunk bytes"),
        ([(key.upper(), payload)], RuntimeError, "invalid hex hash"),
        ([("00", payload)], RuntimeError, "invalid hex hash"),
        ([small[0], (key, bytearray(payload))], TypeError, None),
        ([small[0], [key, payload]], TypeError, None),
        ([small[0], (key, payload, payload)], (TypeError, ValueError), None),
        (tuple(small[:1]), TypeError, None),
    ]:
        with pytest.raises(error, match=match) as caught:
            _install(repo, records)
        assert not isinstance(caught.value, StorageDurabilityError)
    assert not any(_held(repo, small))
    assert _install(repo, small[:MAX_KEYS]) == ([True] * MAX_KEYS, None, False)


@pytest.mark.skipif(
    not hasattr(os, "geteuid") or os.geteuid() == 0, reason="Needs enforced file permissions"
)
def test_storage_failure_keeps_its_type_and_a_retry_succeeds(repo):
    first, second = _chunk(b"first"), _chunk(b"second")
    assert _install(repo, [first]) == ([True], None, False)
    store = repo.root / ".talos/store/chunks"
    store.chmod(0o500)
    try:
        with pytest.raises(StorageDurabilityError) as caught:
            _install(repo, [first, second])
    finally:
        store.chmod(0o700)
    assert caught.value.phase == "create_directory"
    assert caught.value.os_code == 13
    assert not caught.value.installed and not caught.value.recorded
    assert _install(repo, [first, second]) == ([False, True], None, False)


def test_waiting_install_releases_the_interpreter_and_owns_its_buffers(repo):
    pytest.importorskip("fcntl")
    records = [_chunk(os.urandom(100_000)) for _ in range(3)]
    expected = list(records)
    results = []
    lock = repo.root / ".talos/write.lock"
    with subprocess.Popen(
        [sys.executable, "-c", HOLD_LOCK, str(lock)],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
    ) as holder:
        assert holder.stdout.readline().strip() == b"held"
        install = Thread(target=lambda: results.append(_install(repo, records)))
        install.start()
        install.join(0.3)
        waiting = install.is_alive() and holder.poll() is None
        records.clear()
        holder.stdin.close()
        install.join(30)
    assert waiting
    assert results == [([True] * 3, None, False)]
    for key, payload in expected:
        assert repo.export_raw_blob("chunk", key) == payload


@pytest.mark.parametrize("switch", [None, "0", "1"])
def test_batch_route_uses_the_configured_installer(tmp_path, monkeypatch, switch):
    if switch is None:
        monkeypatch.delenv("TALOS_GROUP_INSTALL", raising=False)
    else:
        monkeypatch.setenv("TALOS_GROUP_INSTALL", switch)
    _, client, repo = _hosted(tmp_path)
    calls = []
    original = NativeRepo._install_chunk_page

    def observe(native, records):
        calls.append(len(records))
        return original(native, records)

    monkeypatch.setattr(NativeRepo, "_install_chunk_page", observe)
    page = [_record(i.to_bytes(2, "big")) for i in range(MAX_KEYS + 2)]
    assert list(_outcomes(_write(client, page), page)) == ["stored"] * len(page)
    assert calls == ([MAX_KEYS, 2] if switch == "1" else [])
    assert repo.get_ref("refs/heads/main") is None


@pytest.mark.parametrize("conflict", [False, True])
def test_second_group_error_reports_the_original_offset(tmp_path, monkeypatch, conflict):
    monkeypatch.setenv("TALOS_GROUP_INSTALL", "1")
    _, client, repo = _hosted(tmp_path)
    page = [_record(i.to_bytes(2, "big")) for i in range(MAX_KEYS + 3)]
    bad = MAX_KEYS + 1
    damaged = list(page)
    damaged[bad] = Record(page[bad].key, b"\0wrong")
    if conflict:
        _import(repo, page[bad])
        _refused(_write(client, damaged), 409, "immutable_conflict", bad)
    else:
        _refused(_write(client, damaged), 422, "invalid_blob", bad)
    held = [repo.has_raw_blob("chunk", r.key.hex) for r in page]
    assert held == [i < bad or (conflict and i == bad) for i in range(len(page))]
    assert [o == "identical" for o in _outcomes(_write(client, page), page)] == held


@pytest.mark.parametrize("failed", [0, 1, 2])
def test_group_adoption_requires_each_accessible_winner(tmp_path, monkeypatch, caplog, failed):
    if not hasattr(os, "geteuid") or not os.geteuid():
        pytest.skip("Needs enforced file permissions")
    monkeypatch.setenv("TALOS_GROUP_INSTALL", "1")
    _, client, repo = _hosted(tmp_path)
    records = [_record(data) for data in (b"first", b"second", b"third")]
    _import(repo, *records)
    winner = _chunk_path(repo, records[failed].key)
    mode = winner.stat().st_mode
    winner.chmod(0)
    try:
        _assert_sanitized(_write(client, records), caplog, tmp_path)
    finally:
        winner.chmod(mode)
    assert list(_outcomes(_write(client, records), records)) == ["identical"] * 3


def test_oversized_member_uses_singleton_and_resumes_grouping(tmp_path, monkeypatch):
    monkeypatch.setenv("TALOS_GROUP_INSTALL", "1")
    monkeypatch.setattr(transfer_store, "GROUP_BYTES", 10)
    _, client, repo = _hosted(tmp_path)
    records = [_record(data) for data in (b"abc", b"def", b"oversized!", b"ghi", b"jkl")]
    singletons = []
    original = TalosRepository.import_raw_blob

    def observe(repository, kind, key, payload):
        singletons.append(key)
        return original(repository, kind, key, payload)

    monkeypatch.setattr(TalosRepository, "import_raw_blob", observe)
    assert list(_outcomes(_write(client, records), records)) == ["stored"] * len(records)
    assert singletons == [records[2].key.hex]
    for record in records:
        assert repo.export_raw_blob("chunk", record.key.hex) == record.payload


def test_grouped_write_requires_the_matching_native_binding(tmp_path, monkeypatch):
    from talos_ci.remote.negotiation import WRITE
    from talos_ci.server import ServerSettings, transfer_api

    monkeypatch.delattr(NativeRepo, "_install_chunk_page")
    base = {"data_dir": tmp_path, "accounts_enabled": True, "transfer_capabilities": (WRITE,)}
    assert transfer_api.capabilities(ServerSettings(**base, group_install=False)) == [WRITE]
    assert transfer_api.capabilities(ServerSettings(**base, group_install=True)) == []
