import json

import httpx
import pytest
from talos_ci import TalosRepository
from talos_ci.remote.batch_http import open_batch
from talos_ci.remote.http import HttpRemoteBackend
from talos_ci.remote.negotiation import PROBE, READ, Key, Limits
from talos_ci.remote.transfer import transfer_pin
from test_storage_durability import _alternate_layouts
from test_transfer_tls import hosted, serve_tls

TRACKING = "refs/remotes/origin/main"


def _receive(repo, batch, target, *, selection, interrupt=False):
    native = repo._native
    spec = {
        "remote": "origin",
        "branch": "main",
        "expected": repo.get_ref(TRACKING),
        "target": target,
        "selection": selection,
    }
    with transfer_pin(repo, target):
        handle = native._start_acquisition(json.dumps(spec))
        try:
            while True:
                operation, rows = native._next_requests(handle)
                keys = [Key(*row) for row in rows]
                if operation == "ready":
                    if interrupt:
                        return None
                    return json.loads(native._finish_acquisition(handle))
                if operation == "probe":
                    native._accept_probe(handle, batch.probe(keys))
                    continue
                assert operation == "read"
                for page in batch.read_pages(keys):
                    native._accept_page(
                        handle,
                        [(item.key.kind, item.key.hex, item.payload) for item in page.records],
                    )
                    assert batch.bytes_in_flight == sum(len(item.payload) for item in page.records)
        finally:
            native._cancel_acquisition(handle)


def _publish(source, target, host):
    inventory = source.collect_sync_inventory(target)
    for kind in ("chunk", "layout", "object"):
        for key in inventory[kind + "s"]:
            host.import_raw_blob(kind, key, source.export_raw_blob(kind, key))
    for snapshot in inventory["snapshots"]:
        host.index_imported_snapshot(snapshot)


def test_private_acquisition_over_tls_defers_then_restores_mesh(tmp_path):
    _, source, (_, initial), content, wing = _alternate_layouts(tmp_path)
    (source.root / "note").write_bytes(b"new\n")
    source.add(["note"])
    target = source.commit("new revision")
    app, token, host = hosted(tmp_path / "server", (PROBE, READ))
    _publish(source, target, host)
    dest = TalosRepository.init(tmp_path / "dest")
    with (
        serve_tls(tmp_path, app) as (url, context),
        httpx.Client(verify=context, trust_env=False) as client,
    ):
        dest.remote_add("origin", url)
        backend = HttpRemoteBackend(url, client=client, token=token)
        batch = open_batch(backend, limits=Limits(max_records=1), required=True)
        assert "subset-v1" not in batch.metadata["capabilities"]
        policy = {"mode": "subset", "depth": 1, "blobless": True}
        _receive(dest, batch, target, selection=policy, interrupt=True)
        assert dest.get_ref(TRACKING) is None
        assert not dest.has_raw_blob("layout", content)
        partial = _receive(dest, batch, target, selection=policy)
        assert partial["chunks_transferred"] == 0
        assert [row["id"] for row in dest.log(TRACKING)] == [target]
        _receive(dest, batch, target, selection={"mode": "deepen", "depth": 1})
        assert {row["id"] for row in dest.log(TRACKING)} == {initial, target}
        completed = _receive(dest, batch, target, selection={"mode": "unshallow"})
        assert completed["chunks_transferred"] > 0
        assert dest.read_snapshot_file(TRACKING, "wing.stl") == wing
        assert dest.export_raw_blob("layout", content) == source.export_raw_blob("layout", content)
        assert not (dest.root / "wing.stl").exists()
        assert dest.get_ref("refs/heads/main") is None
        assert dest.collect_sync_inventory(target) == source.collect_sync_inventory(target)
        assert dest.audit_verify()["valid"]
        batch.close()


def test_selection_change_before_finish_is_terminal_and_retryable(tmp_path):
    plain, meshed, (_, target), content, wing = _alternate_layouts(tmp_path)
    repo = TalosRepository.init(tmp_path / "dest")
    app, token, host = hosted(tmp_path / "server", (PROBE, READ))
    _publish(meshed, target, host)
    with (
        serve_tls(tmp_path, app) as (url, context),
        httpx.Client(verify=context, trust_env=False) as client,
    ):
        backend = HttpRemoteBackend(url, client=client, token=token)
        batch = backend.batch(required=True)
        native = repo._native
        spec = {
            "remote": "origin",
            "branch": "main",
            "expected": None,
            "target": target,
            "selection": {"mode": "full"},
        }
        with transfer_pin(repo, target):
            handle = native._start_acquisition(json.dumps(spec))
            while True:
                op, keys = native._next_requests(handle)
                if op == "ready":
                    break
                assert op == "read"
                native._accept_page(handle, [(*key, meshed.export_raw_blob(*key)) for key in keys])
            repo.import_raw_blob("layout", content, plain.export_raw_blob("layout", content))
            with pytest.raises(RuntimeError, match="layout .* changed"):
                native._finish_acquisition(handle)
        assert repo.get_ref(TRACKING) is None
        assert repo.export_raw_blob("layout", content) == plain.export_raw_blob("layout", content)
        result = _receive(repo, batch, target, selection={"mode": "full"})
        assert result["layouts_transferred"] == 1
        assert repo.read_snapshot_file(TRACKING, "wing.stl") == wing
        batch.close()
